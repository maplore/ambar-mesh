use std::collections::HashMap;

use chrono::{NaiveDateTime, TimeZone, Utc};
use reqwest::Client;
use serde::Deserialize;
use thiserror::Error;

use crate::geo::{
    drift_wind, haversine_km, planetary_zone, round1, round2, round4, sanitize_id, MS_TO_KT,
};
use crate::model::{RxStation, TrackPoint, UploaderHit};
use crate::sondehub::{base_callsign, downsample_points, RawBalloon};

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
    time: String,
    #[allow(dead_code)]
    tx_loc: String,
    tx_lat: f64,
    tx_lon: f64,
    power: i16,
    band: i16,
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

pub fn enrich_wspr_drift(pts: &mut [TrackPoint]) {
    for i in 1..pts.len() {
        let mut best: Option<(f64, f64)> = None;
        for back in (0..i).rev() {
            let prev = &pts[back];
            let curr = &pts[i];
            let dt = curr.ts - prev.ts;
            if dt < 9000 {
                continue;
            }
            if dt > 28_800 {
                break;
            }
            let dist_km = haversine_km(prev.lat, prev.lon, curr.lat, curr.lon);
            if dist_km < 150.0 {
                continue;
            }
            if let Some((spd_ms, hdg)) =
                drift_wind(prev.lat, prev.lon, prev.ts, curr.lat, curr.lon, curr.ts)
            {
                if spd_ms <= 95.0 {
                    best = Some((spd_ms, hdg));
                    break;
                }
            }
        }
        if let Some((spd_ms, hdg)) = best {
            pts[i].obs_kt = Some(round1(spd_ms * MS_TO_KT));
            pts[i].obs_deg = Some(round1(hdg));
        }
    }
}

pub async fn fetch_wspr_data(client: &Client) -> Result<WsprBundle, WsprError> {
    let q_stats = "SELECT toString(max(time)) AS latest, count() AS spots_24h, uniqExact(rx_sign) AS uniq_rx FROM wspr.rx WHERE time > now() - INTERVAL 24 HOUR FORMAT JSON";

    let q_tracks = "\
        WITH movers AS ( \
            SELECT tx_sign, toMinute(time) % 10 AS slot \
            FROM wspr.rx \
            WHERE time > now() - INTERVAL 24 HOUR \
              AND NOT match(tx_sign, '^[01Q].[0-9]') \
              AND tx_sign NOT LIKE '%/%' \
              AND power <= 20 \
              AND length(tx_loc) >= 4 \
            GROUP BY tx_sign, slot \
            HAVING uniqExact(substring(tx_loc, 1, 4)) >= 2 AND uniqExact(time) >= 4 \
        ) \
        SELECT r.tx_sign AS tx_sign, toUInt8(toMinute(r.time) % 10) AS slot, \
               toString(r.time) AS time, argMax(r.tx_loc, r.snr) AS tx_loc, \
               avg(r.tx_lat) AS tx_lat, avg(r.tx_lon) AS tx_lon, \
               any(r.power) AS power, any(r.band) AS band, \
               toUInt32(count()) AS rx_cnt, toFloat64(max(r.snr)) AS max_snr, \
               toUInt32(max(r.distance)) AS max_dist, \
               argMax(r.rx_sign, r.snr) AS top_rx_sign, \
               toFloat64(argMax(r.rx_lat, r.snr)) AS top_rx_lat, \
               toFloat64(argMax(r.rx_lon, r.snr)) AS top_rx_lon \
        FROM wspr.rx r \
        INNER JOIN movers m ON r.tx_sign = m.tx_sign AND (toMinute(r.time) % 10) = m.slot \
        WHERE r.time > now() - INTERVAL 24 HOUR AND r.power <= 20 \
        GROUP BY r.tx_sign, slot, r.time \
        ORDER BY r.tx_sign, slot, r.time \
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
    let mut grouped: HashMap<(String, u8), Vec<TrackRow>> = HashMap::new();
    for r in track_rows {
        grouped
            .entry((r.tx_sign.clone(), r.slot))
            .or_default()
            .push(r);
    }

    let mut tracks = Vec::new();
    for ((tx_sign, slot), rows) in grouped {
        let mut pts: Vec<TrackPoint> = Vec::with_capacity(rows.len());
        let mut last_band = 14i16;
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
            if let Some(prev) = pts.last() {
                let dt = (ts - prev.ts).max(1) as f64;
                let dist_km = haversine_km(prev.lat, prev.lon, r.tx_lat, r.tx_lon);
                if dist_km > 450.0 && (dist_km * 1000.0 / dt) > 125.0 {
                    continue;
                }
            }
            last_band = r.band;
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
                // Keep most recent unique hearing stations (up to 6)
                if let Some(ex) = top_rx.iter_mut().find(|u| u.callsign == r.top_rx_sign) {
                    ex.snr = Some(round1(r.max_snr));
                    ex.dist_km = Some(d_km);
                } else {
                    if top_rx.len() >= 6 {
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

            pts.push(TrackPoint {
                ts,
                iso,
                lat: round4(r.tx_lat),
                lon: round4(r.tx_lon),
                alt_m: 12_000.0,
                temp_c: None,
                obs_kt: None,
                obs_deg: None,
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

        let id = format!("{}-S{}", tx_sign, slot);
        let slug = sanitize_id(&id);
        let mw = (10_f64.powf(last_pwr as f64 / 10.0)).round() as u32;
        tracks.push(RawBalloon {
            id,
            slug,
            callsign: tx_sign,
            source: "wspr_live".to_string(),
            modulation: "WSPR".to_string(),
            alt_source: "estimated_float".to_string(),
            hardware_type: Some(format!("WSPR Beacon ({} mW · slot :0{})", mw, slot)),
            software_name: Some("wspr.live ClickHouse".to_string()),
            detail: Some(format!(
                "4-char Maidenhead HF track · {} dBm ({} mW) · max hop {:.0} km · altitude assumed 12 km / 200 hPa",
                last_pwr, mw, max_dist_km
            )),
            comment: None,
            batt_v: None,
            sats: None,
            power_dbm: Some(last_pwr),
            days_aloft: None,
            launch_date: None,
            frequency_mhz: band_to_mhz(last_band),
            rx_count: last_rx,
            max_rx_km: if max_dist_km > 0.0 { Some(round1(max_dist_km)) } else { None },
            snr: last_snr,
            uploaders: top_rx,
            points: sampled,
        });
    }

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
