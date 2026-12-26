use std::collections::HashMap;

use chrono::{NaiveDateTime, TimeZone, Utc};
use reqwest::Client;
use serde::Deserialize;
use thiserror::Error;

use crate::geo::{
    haversine_km, is_physically_reachable, planetary_zone, round1, round2, round4, sanitize_id,
    uv_to_wind, MS_TO_KT,
};
use crate::model::{RxStation, TrackPoint, UploaderHit};
use crate::sondehub::{
    base_callsign, downsample_points, fit_segment_velocity_ols, split_kinematic_tracks, RawBalloon,
};

#[derive(Debug, Error)]
pub enum WsprError {
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Deserialize)]
struct ChResp<T> {
    data: Vec<T>,
}

#[derive(Debug, Deserialize)]
struct StatsRow {
    latest: String,
    spots_24h: u64,
    uniq_rx: u64,
}

#[derive(Debug, Deserialize)]
struct TrackRow {
    tx_sign: String,
    slot: u8,
    band: i16,
    time: String,
    tx_loc: String,
    tx_lat: f64,
    tx_lon: f64,
    power: i16,
    rx_cnt: u32,
    max_snr: f64,
    max_dist: u32,
    top_rx_sign: String,
    top_rx_lat: f64,
    top_rx_lon: f64,
}

#[derive(Debug, Deserialize)]
struct RxRow {
    rx_sign: String,
    rx_loc: String,
    lat: f64,
    lon: f64,
    spots: u64,
    uniq_tx: u32,
    max_dist: u32,
    bands: Vec<i16>,
    sw: String,
    last_seen: String,
}

#[derive(Debug, Clone)]
pub struct WsprBundle {
    pub latest_utc: Option<String>,
    pub spots_24h: u64,
    pub uniq_rx_24h: u64,
    pub tracks: Vec<RawBalloon>,
    pub rx_stations: Vec<RxStation>,
}

async fn ch_query<T: for<'de> Deserialize<'de>>(
    client: &Client,
    sql: &str,
) -> Result<Vec<T>, WsprError> {
    let resp = client
        .get("https://db1.wspr.live/")
        .query(&[("query", sql)])
        .send()
        .await?
        .error_for_status()?;
    let parsed: ChResp<T> = resp.json().await?;
    Ok(parsed.data)
}

fn parse_ch_time(s: &str) -> Option<(i64, String)> {
    let ndt = NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%d %H:%M:%S").ok()?;
    let dt = Utc.from_utc_datetime(&ndt);
    Some((
        dt.timestamp(),
        dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    ))
}

fn band_to_mhz(band: i16) -> Option<f64> {
    match band {
        7 => Some(7.0401),
        10 => Some(10.1402),
        14 => Some(14.0971),
        18 => Some(18.1061),
        21 => Some(21.0961),
        24 => Some(24.9261),
        28 => Some(28.1261),
        _ => None,
    }
}

/// Estimate drift velocity for 4-character WSPR-only tracks using long baselines (150–360 min)
/// with honest 55 km 4-char Maidenhead uncertainty.
pub fn enrich_wspr_drift(pts: &mut [TrackPoint]) {
    if pts.len() < 2 {
        return;
    }
    for p in pts.iter_mut() {
        if p.pos_precision_km.is_none() {
            p.pos_precision_km = Some(55.0);
        }
    }
    let snap = pts.to_vec();
    for i in 1..snap.len() {
        let curr = &snap[i];
        let sigma_pos = curr.pos_precision_km.unwrap_or(55.0);
        let mut chosen_start: Option<usize> = None;

        let mut j = i;
        while j > 0 {
            let next_pt = &snap[j];
            let prev_pt = &snap[j - 1];
            if !is_physically_reachable(
                prev_pt.lat,
                prev_pt.lon,
                prev_pt.ts,
                next_pt.lat,
                next_pt.lon,
                next_pt.ts,
                160.0,
            ) {
                break;
            }
            j -= 1;
            let dt = curr.ts - snap[j].ts;
            if dt > 28_800 {
                break;
            }
            if dt >= 9000 {
                let dist_km = haversine_km(snap[j].lat, snap[j].lon, curr.lat, curr.lon);
                if dist_km >= 140.0 {
                    chosen_start = Some(j);
                    if dt >= 14_400 {
                        break;
                    }
                }
            }
        }

        if let Some(s_idx) = chosen_start {
            let slice = &snap[s_idx..=i];
            if let Some((vx, vy, sigma_kt)) = fit_segment_velocity_ols(slice, sigma_pos) {
                let (spd_ms, heading_to, _) = uv_to_wind(vx, vy);
                if spd_ms <= 95.0 {
                    pts[i].obs_kt = Some(round1(spd_ms * MS_TO_KT));
                    pts[i].obs_deg = Some(round1(heading_to));
                    pts[i].obs_uncertainty_kt = Some(round1(sigma_kt));
                    pts[i].obs_baseline_min = Some(round1((curr.ts - slice[0].ts) as f64 / 60.0));
                    pts[i].obs_from_ts = Some(slice[0].ts);
                    pts[i].obs_from_lat = Some(slice[0].lat);
                    pts[i].obs_from_lon = Some(slice[0].lon);
                }
            }
        }
    }
}

pub async fn fetch_wspr_data(client: &Client) -> Result<WsprBundle, WsprError> {
    let q_stats = "SELECT toString(max(time)) AS latest, count() AS spots_24h, uniqExact(rx_sign) AS uniq_rx FROM wspr.rx WHERE time > now() - INTERVAL 24 HOUR FORMAT JSON";

    // Part 4 fix: group strictly by (tx_sign, slot, band) so shared callsigns flying on
    // different bands (e.g. KJ6MEL on 30m + 10m) are NEVER merged into one teleporting track!
    let q_tracks = "\
        WITH movers AS ( \
            SELECT tx_sign, toMinute(time) % 10 AS slot, band \
            FROM wspr.rx \
            WHERE time > now() - INTERVAL 24 HOUR \
              AND NOT match(tx_sign, '^[01Q].[0-9]') \
              AND tx_sign NOT LIKE '%/%' \
              AND power <= 20 \
              AND length(tx_loc) >= 4 \
            GROUP BY tx_sign, slot, band \
            HAVING uniqExact(substring(tx_loc, 1, 4)) >= 2 AND uniqExact(time) >= 4 \
        ) \
        SELECT r.tx_sign AS tx_sign, toUInt8(toMinute(r.time) % 10) AS slot, \
               r.band AS band, \
               toString(r.time) AS time, argMax(r.tx_loc, r.snr) AS tx_loc, \
               avg(r.tx_lat) AS tx_lat, avg(r.tx_lon) AS tx_lon, \
               any(r.power) AS power, \
               toUInt32(count()) AS rx_cnt, toFloat64(max(r.snr)) AS max_snr, \
               toUInt32(max(r.distance)) AS max_dist, \
               argMax(r.rx_sign, r.snr) AS top_rx_sign, \
               toFloat64(argMax(r.rx_lat, r.snr)) AS top_rx_lat, \
               toFloat64(argMax(r.rx_lon, r.snr)) AS top_rx_lon \
        FROM wspr.rx r \
        INNER JOIN movers m \
          ON r.tx_sign = m.tx_sign \
         AND (toMinute(r.time) % 10) = m.slot \
         AND r.band = m.band \
        WHERE r.time > now() - INTERVAL 24 HOUR AND r.power <= 20 \
        GROUP BY r.tx_sign, slot, r.band, r.time \
        ORDER BY r.tx_sign, slot, r.band, r.time \
        FORMAT JSON";

    let q_rx = "\
        SELECT rx_sign, any(rx_loc) AS rx_loc, \
               round(avg(rx_lat), 3) AS lat, round(avg(rx_lon), 3) AS lon, \
               count() AS spots, toUInt32(uniqExact(tx_sign)) AS uniq_tx, \
               toUInt32(max(distance)) AS max_dist, \
               groupUniqArray(8)(band) AS bands, \
               anyIf(version, version != '') AS sw, \
               toString(max(time)) AS last_seen \
        FROM wspr.rx \
        WHERE time > now() - INTERVAL 24 HOUR \
          AND abs(rx_lat) <= 90 AND abs(rx_lon) <= 180 \
          AND NOT (abs(rx_lat) < 0.01 AND abs(rx_lon) < 0.01) \
        GROUP BY rx_sign \
        ORDER BY spots DESC \
        LIMIT 2500 \
        FORMAT JSON";

    let (stats_res, tracks_res, rx_res) = tokio::join!(
        ch_query::<StatsRow>(client, q_stats),
        ch_query::<TrackRow>(client, q_tracks),
        ch_query::<RxRow>(client, q_rx),
    );

    let stats_rows = stats_res?;
    let (latest_utc, spots_24h, uniq_rx_24h) = stats_rows
        .into_iter()
        .next()
        .map(|s| {
            let iso = parse_ch_time(&s.latest).map(|(_, i)| i).or(Some(s.latest));
            (iso, s.spots_24h, s.uniq_rx)
        })
        .unwrap_or((None, 0, 0));

    let track_rows = tracks_res?;
    let mut grouped: HashMap<(String, u8, i16), Vec<TrackRow>> = HashMap::new();
    for r in track_rows {
        grouped
            .entry((r.tx_sign.clone(), r.slot, r.band))
            .or_default()
            .push(r);
    }

    let mut tracks = Vec::new();
    for ((tx_sign, slot, band), rows) in grouped {
        let mut raw_pts: Vec<TrackPoint> = Vec::with_capacity(rows.len());
        let mut last_pwr = 10i16;
        let mut last_rx = 1u32;
        let mut last_snr = None;
        let mut max_dist_km: f64 = 0.0;
        let mut top_rx: Vec<UploaderHit> = Vec::new();

        for r in rows {
            if r.tx_lat.abs() > 89.5 || r.tx_lon.abs() > 180.0 {
                continue;
            }
            let Some((ts, iso)) = parse_ch_time(&r.time) else {
                continue;
            };
            last_pwr = r.power;
            last_rx = r.rx_cnt;
            last_snr = Some(round1(r.max_snr));
            if (r.max_dist as f64) > max_dist_km {
                max_dist_km = r.max_dist as f64;
            }
            if !r.top_rx_sign.is_empty()
                && r.top_rx_lat.abs() <= 90.0
                && r.top_rx_lon.abs() <= 180.0
            {
                let d_km = round1(haversine_km(r.tx_lat, r.tx_lon, r.top_rx_lat, r.top_rx_lon));
                if let Some(ex) = top_rx.iter_mut().find(|u| u.callsign == r.top_rx_sign) {
                    ex.snr = Some(round1(r.max_snr));
                    ex.dist_km = Some(d_km);
                } else {
                    if top_rx.len() >= 8 {
                        top_rx.remove(0);
                    }
                    top_rx.push(UploaderHit {
                        callsign: r.top_rx_sign.clone(),
                        lat: Some(round2(r.top_rx_lat)),
                        lon: Some(round2(r.top_rx_lon)),
                        snr: Some(round1(r.max_snr)),
                        freq_mhz: band_to_mhz(r.band),
                        dist_km: Some(d_km),
                    });
                }
            }

            let prec_km = if r.tx_loc.trim().len() >= 6 {
                3.2
            } else {
                55.0
            };
            raw_pts.push(TrackPoint {
                ts,
                iso,
                lat: round4(r.tx_lat),
                lon: round4(r.tx_lon),
                alt_m: 12_000.0,
                temp_c: None,
                obs_kt: None,
                obs_deg: None,
                obs_uncertainty_kt: None,
                obs_baseline_min: None,
                obs_from_ts: None,
                obs_from_lat: None,
                obs_from_lon: None,
                pos_precision_km: Some(prec_km),
                ecmwf_kt: None,
                ecmwf_deg: None,
                gfs_kt: None,
                gfs_deg: None,
                err_ecmwf_kt: None,
                err_gfs_kt: None,
                rx_count: Some(r.rx_cnt),
                snr: Some(round1(r.max_snr)),
            });
        }

        // Part 4 fix: split any remaining simultaneous balloons sharing callsign + slot + band
        // using physical <= 250 kt reachability (+140 km grace for 4-char Maidenhead cell width).
        let split = split_kinematic_tracks(raw_pts, 140.0);
        let multi = split.len() > 1;

        for (t_idx, pts) in split.into_iter().enumerate() {
            if pts.len() < 4 {
                continue;
            }
            let first = &pts[0];
            let last = pts.last().unwrap();
            let net_km = haversine_km(first.lat, first.lon, last.lat, last.lon);
            if net_km < 80.0 {
                continue;
            }

            let mut sampled = downsample_points(pts, 120);
            enrich_wspr_drift(&mut sampled);

            let id = if multi {
                format!("{}-S{}-B{}-T{}", tx_sign, slot, band, t_idx + 1)
            } else {
                format!("{}-S{}-B{}", tx_sign, slot, band)
            };
            let slug = sanitize_id(&id);
            let mw = (10_f64.powf(last_pwr as f64 / 10.0)).round() as u32;
            tracks.push(RawBalloon {
                id,
                slug,
                callsign: tx_sign.clone(),
                source: "wspr_live".to_string(),
                modulation: "WSPR".to_string(),
                alt_source: "estimated_float".to_string(),
                hardware_type: Some(format!(
                    "WSPR Beacon ({} mW · slot :0{} · {} MHz)",
                    mw, slot, band
                )),
                software_name: Some("wspr.live ClickHouse".to_string()),
                detail: Some(format!(
                    "4-char Maidenhead HF track · {} dBm ({} mW) · {} MHz · max hop {:.0} km · altitude assumed 12 km / 200 hPa",
                    last_pwr, mw, band, max_dist_km
                )),
                comment: None,
                batt_v: None,
                sats: None,
                power_dbm: Some(last_pwr),
                days_aloft: None,
                launch_date: None,
                frequency_mhz: band_to_mhz(band),
                rx_count: last_rx,
                max_rx_km: if max_dist_km > 0.0 {
                    Some(round1(max_dist_km))
                } else {
                    None
                },
                snr: last_snr,
                uploaders: top_rx.clone(),
                points: sampled,
            });
        }
    }

    // Deduplicate multi-band transmitters on the SAME physical balloon:
    // if two WSPR tracks share (callsign, slot) on different bands AND their latest
    // fixes are within 160 km, keep the higher-fix-count track as the canonical craft.
    tracks.sort_by_key(|t| std::cmp::Reverse(t.points.len()));
    let mut dedup_tracks: Vec<RawBalloon> = Vec::with_capacity(tracks.len());
    for tr in tracks {
        let Some(last_new) = tr.points.last() else {
            continue;
        };
        let slot_prefix = tr.id.split("-B").next().unwrap_or(&tr.id);
        let same_physical = dedup_tracks.iter().any(|ex| {
            let ex_prefix = ex.id.split("-B").next().unwrap_or(&ex.id);
            if ex_prefix != slot_prefix {
                return false;
            }
            ex.points
                .last()
                .map(|el| haversine_km(last_new.lat, last_new.lon, el.lat, el.lon) <= 160.0)
                .unwrap_or(false)
        });
        if !same_physical {
            dedup_tracks.push(tr);
        }
    }
    let tracks = dedup_tracks;

    let rx_rows = rx_res?;
    let rx_stations: Vec<RxStation> = rx_rows
        .into_iter()
        .map(|r| {
            let (zone, sparse) = planetary_zone(r.lat, r.lon);
            let sw = if r.sw.trim().is_empty() {
                None
            } else {
                Some(r.sw.trim().to_string())
            };
            let last_iso = parse_ch_time(&r.last_seen)
                .map(|(_, i)| i)
                .unwrap_or(r.last_seen);
            let mut bands = r.bands;
            bands.sort();
            RxStation {
                id: format!("RX-{}", r.rx_sign),
                callsign: r.rx_sign,
                loc: r.rx_loc,
                lat: round2(r.lat),
                lon: round2(r.lon),
                spots_24h: r.spots,
                uniq_tx_24h: r.uniq_tx,
                max_dist_km: r.max_dist,
                bands,
                receiver_sw: sw,
                last_seen_iso: last_iso,
                zone: zone.to_string(),
                sparse_corridor: sparse,
            }
        })
        .collect();

    Ok(WsprBundle {
        latest_utc,
        spots_24h,
        uniq_rx_24h,
        tracks,
        rx_stations,
    })
}

pub fn merge_wspr_into_sondehub(
    sondehub: Vec<RawBalloon>,
    wspr_tracks: Vec<RawBalloon>,
) -> Vec<RawBalloon> {
    let mut merged = sondehub;
    for wt in wspr_tracks {
        let Some(wlast) = wt.points.last() else {
            continue;
        };
        let wbase = base_callsign(&wt.callsign);
        let duplicate = merged.iter().any(|sb| {
            if base_callsign(&sb.callsign) != wbase {
                return false;
            }
            if let Some(slast) = sb.points.last() {
                haversine_km(wlast.lat, wlast.lon, slast.lat, slast.lon) < 550.0
            } else {
                false
            }
        });
        if !duplicate {
            merged.push(wt);
        }
    }
    merged
}
