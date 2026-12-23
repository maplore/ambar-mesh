use std::collections::HashMap;

use chrono::{DateTime, Utc};
use reqwest::Client;
use serde_json::Value;
use thiserror::Error;
use tracing::warn;

use crate::geo::{
    drift_wind, haversine_km, latlon_to_maidenhead, planetary_zone, round1, round2, round4,
    sanitize_id, MS_TO_KT,
};
use crate::model::{ModelComparison, SondeSummary, SoundingLevel, TrackPoint, UploaderHit};

#[derive(Debug, Error)]
pub enum SondeHubError {
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("JSON parse failed: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone)]
pub struct RawBalloon {
    pub id: String,
    pub slug: String,
    pub callsign: String,
    pub source: String,
    pub modulation: String,
    pub alt_source: String,
    pub hardware_type: Option<String>,
    pub software_name: Option<String>,
    pub detail: Option<String>,
    pub comment: Option<String>,
    pub batt_v: Option<f64>,
    pub sats: Option<u32>,
    pub power_dbm: Option<i16>,
    pub days_aloft: Option<u32>,
    pub launch_date: Option<String>,
    pub frequency_mhz: Option<f64>,
    pub rx_count: u32,
    pub max_rx_km: Option<f64>,
    pub snr: Option<f64>,
    pub uploaders: Vec<UploaderHit>,
    pub points: Vec<TrackPoint>,
}

fn as_f64_flex(v: Option<&Value>) -> Option<f64> {
    let val = v?;
    if let Some(f) = val.as_f64() {
        if f.is_finite() {
            return Some(f);
        }
    } else if let Some(s) = val.as_str() {
        if let Ok(f) = s.trim().parse::<f64>() {
            if f.is_finite() {
                return Some(f);
            }
        }
    }
    None
}

fn as_u32_flex(v: Option<&Value>) -> Option<u32> {
    let f = as_f64_flex(v)?;
    if (0.0..=1_000_000.0).contains(&f) {
        Some(f.round() as u32)
    } else {
        None
    }
}

fn as_str_clean(v: Option<&Value>, max_len: usize) -> Option<String> {
    let s = v?.as_str()?.trim();
    if s.is_empty() {
        return None;
    }
    Some(s.chars().take(max_len).collect())
}

fn parse_pos_str(v: Option<&Value>) -> Option<(f64, f64)> {
    let s = v?.as_str()?.trim();
    let mut parts = s.split(',');
    let lat: f64 = parts.next()?.trim().parse().ok()?;
    let lon: f64 = parts.next()?.trim().parse().ok()?;
    if lat.abs() <= 90.0 && lon.abs() <= 180.0 && !(lat.abs() < 1e-4 && lon.abs() < 1e-4) {
        Some((round3(lat), round3(lon)))
    } else {
        None
    }
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

fn parse_ts(v: Option<&Value>) -> Option<(i64, String)> {
    let s = v?.as_str()?;
    let dt = DateTime::parse_from_rfc3339(s).ok()?.with_timezone(&Utc);
    Some((
        dt.timestamp(),
        dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    ))
}

fn extract_uploaders(rec: &Value, node_lat: f64, node_lon: f64) -> Vec<UploaderHit> {
    let primary_call = as_str_clean(rec.get("uploader_callsign"), 40);
    let primary_pos = parse_pos_str(rec.get("uploader_position"));
    let mut hits: Vec<UploaderHit> = Vec::new();

    if let Some(arr) = rec.get("uploaders").and_then(|u| u.as_array()) {
        for item in arr.iter().take(12) {
            let Some(call) = as_str_clean(item.get("uploader_callsign"), 40) else {
                continue;
            };
            let (ulat, ulon) = if primary_call.as_deref() == Some(call.as_str()) {
                primary_pos
                    .map(|(a, b)| (Some(a), Some(b)))
                    .unwrap_or((None, None))
            } else {
                (None, None)
            };
            let dist_km = match (ulat, ulon) {
                (Some(a), Some(b)) => Some(round1(haversine_km(node_lat, node_lon, a, b))),
                _ => None,
            };
            hits.push(UploaderHit {
                callsign: call,
                lat: ulat,
                lon: ulon,
                snr: as_f64_flex(item.get("snr")).map(round1),
                freq_mhz: as_f64_flex(item.get("frequency")).map(round4),
                dist_km,
            });
        }
    }

    if hits.is_empty() {
        if let Some(call) = primary_call {
            let (ulat, ulon) = primary_pos
                .map(|(a, b)| (Some(a), Some(b)))
                .unwrap_or((None, None));
            let dist_km = match (ulat, ulon) {
                (Some(a), Some(b)) => Some(round1(haversine_km(node_lat, node_lon, a, b))),
                _ => None,
            };
            hits.push(UploaderHit {
                callsign: call,
                lat: ulat,
                lon: ulon,
                snr: as_f64_flex(rec.get("snr")).map(round1),
                freq_mhz: as_f64_flex(rec.get("frequency")).map(round4),
                dist_km,
            });
        }
    }
    hits
}

pub fn base_callsign(call: &str) -> String {
    call.split('-')
        .next()
        .unwrap_or(call)
        .trim()
        .to_ascii_uppercase()
}

pub fn downsample_points(pts: Vec<TrackPoint>, max_len: usize) -> Vec<TrackPoint> {
    if pts.len() <= max_len || max_len < 4 {
        return pts;
    }
    let step = (pts.len() - 1) as f64 / (max_len - 1) as f64;
    let mut out = Vec::with_capacity(max_len);
    for i in 0..max_len {
        let idx = ((i as f64) * step).round() as usize;
        let clamped = idx.min(pts.len() - 1);
        if out
            .last()
            .map(|p: &TrackPoint| p.ts == pts[clamped].ts)
            .unwrap_or(false)
        {
            continue;
        }
        out.push(pts[clamped].clone());
    }
    if let Some(last) = pts.last() {
        if out.last().map(|p| p.ts != last.ts).unwrap_or(true) {
            out.push(last.clone());
        }
    }
    out
}

pub fn enrich_track_drift(pts: &mut [TrackPoint]) {
    for i in 1..pts.len() {
        let mut chosen: Option<(f64, f64)> = None;
        let mut fallback: Option<(f64, f64)> = None;
        for back in 1..=i.min(20) {
            let prev = &pts[i - back];
            let curr = &pts[i];
            let dt = curr.ts - prev.ts;
            if dt < 120 {
                continue;
            }
            if let Some((spd_ms, hdg)) =
                drift_wind(prev.lat, prev.lon, prev.ts, curr.lat, curr.lon, curr.ts)
            {
                let dist_km = haversine_km(prev.lat, prev.lon, curr.lat, curr.lon);
                if dt >= 2400 && dist_km >= 20.0 {
                    chosen = Some((spd_ms, hdg));
                    break;
                } else if dt >= 480 && dist_km >= 2.5 && fallback.is_none() {
                    fallback = Some((spd_ms, hdg));
                }
            }
        }
        if let Some((spd_ms, hdg)) = chosen.or(fallback) {
            if pts[i].obs_deg.is_none() {
                pts[i].obs_deg = Some(round1(hdg));
            }
            if pts[i].obs_kt.is_none() || chosen.is_some() {
                pts[i].obs_kt = Some(round1(spd_ms * MS_TO_KT));
                pts[i].obs_deg = Some(round1(hdg));
            }
        }
    }
}

pub async fn fetch_amateur_balloons(
    client: &Client,
    now_ts: i64,
) -> Result<(Vec<RawBalloon>, usize), SondeHubError> {
    let url = "https://api.v2.sondehub.org/amateur/telemetry?duration=1d";
    let resp = client.get(url).send().await?.error_for_status()?;
    let root: HashMap<String, HashMap<String, Value>> = resp.json().await?;
    let raw_count = root.len();

    let mut balloons = Vec::new();
    for (callsign, records) in root {
        let mut parsed: Vec<(i64, String, Value)> = Vec::with_capacity(records.len());
        for (ts_key, val) in records {
            let parsed_dt = parse_ts(val.get("datetime"))
                .or_else(|| parse_ts(val.get("time_received")))
                .or_else(|| {
                    DateTime::parse_from_rfc3339(&ts_key).ok().map(|d| {
                        let u = d.with_timezone(&Utc);
                        (
                            u.timestamp(),
                            u.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                        )
                    })
                });
            let Some((ts, iso)) = parsed_dt else {
                continue;
            };
            if ts > now_ts + 900 {
                continue;
            }
            parsed.push((ts, iso, val));
        }
        parsed.sort_by_key(|(ts, _, _)| *ts);

        let mut pts: Vec<TrackPoint> = Vec::new();
        let mut max_alt: f64 = 0.0;
        let mut modulation = String::from("UNKNOWN");
        let mut hardware_type = None;
        let mut software_name = None;
        let mut detail = None;
        let mut comment = None;
        let mut batt_v = None;
        let mut sats = None;
        let mut days_aloft = None;
        let mut launch_date = None;
        let mut frequency_mhz = None;
        let mut rx_count: u32 = 1;
        let mut last_snr = None;
        let mut last_uploaders: Vec<UploaderHit> = Vec::new();

        for (ts, iso, v) in parsed {
            let Some(lat) = as_f64_flex(v.get("lat")) else {
                continue;
            };
            let Some(lon) = as_f64_flex(v.get("lon")) else {
                continue;
            };
            if lat.abs() > 90.0 || lon.abs() > 180.0 || (lat.abs() < 1e-4 && lon.abs() < 1e-4) {
                continue;
            }
            let alt_m = as_f64_flex(v.get("alt")).unwrap_or(0.0);
            if !(-500.0..=55_000.0).contains(&alt_m) {
                continue;
            }
            if alt_m > max_alt {
                max_alt = alt_m;
            }
            if let Some(m) = as_str_clean(v.get("modulation"), 40) {
                modulation = m;
            }
            if let Some(hw) =
                as_str_clean(v.get("type"), 60).or_else(|| as_str_clean(v.get("device"), 60))
            {
                hardware_type = Some(hw);
            }
            if let Some(sw) = as_str_clean(v.get("software_name"), 60) {
                software_name = Some(sw);
            }
            if let Some(dtl) = as_str_clean(v.get("detail"), 160) {
                detail = Some(dtl);
            }
            if let Some(c) = as_str_clean(v.get("comment"), 160) {
                comment = Some(c);
            }
            if let Some(b) = as_f64_flex(v.get("batt")) {
                batt_v = Some(round2(b));
            }
            if let Some(st) = as_u32_flex(v.get("sats")) {
                sats = Some(st);
            }
            if let Some(d) = as_u32_flex(v.get("days_aloft")) {
                days_aloft = Some(d);
            }
            if let Some(ld) = as_str_clean(v.get("launch_date"), 24) {
                launch_date = Some(ld);
            }
            if let Some(f) = as_f64_flex(v.get("frequency")) {
                frequency_mhz = Some(round4(f));
            }

            let ups = extract_uploaders(&v, lat, lon);
            if !ups.is_empty() {
                rx_count = ups.len() as u32;
                last_uploaders = ups;
            }
            let snr = as_f64_flex(v.get("snr")).map(round1);
            if snr.is_some() {
                last_snr = snr;
            }

            let temp_c = as_f64_flex(v.get("temp"))
                .filter(|t| (-100.0..=60.0).contains(t))
                .map(round1);
            let obs_kt = as_f64_flex(v.get("vel_h"))
                .filter(|s| (0.0..=115.0).contains(s))
                .map(|s| round1(s * MS_TO_KT));
            let obs_deg = as_f64_flex(v.get("heading"))
                .filter(|h| (0.0..=360.0).contains(h))
                .map(round1);

            if let Some(prev) = pts.last_mut() {
                if ts - prev.ts < 60 {
                    *prev = TrackPoint {
                        ts,
                        iso,
                        lat: round4(lat),
                        lon: round4(lon),
                        alt_m: round1(alt_m),
                        temp_c: temp_c.or(prev.temp_c),
                        obs_kt: obs_kt.or(prev.obs_kt),
                        obs_deg: obs_deg.or(prev.obs_deg),
                        ecmwf_kt: None,
                        ecmwf_deg: None,
                        gfs_kt: None,
                        gfs_deg: None,
                        err_ecmwf_kt: None,
                        err_gfs_kt: None,
                        rx_count: Some(rx_count),
                        snr: snr.or(prev.snr),
                    };
                    continue;
                }
            }

            pts.push(TrackPoint {
                ts,
                iso,
                lat: round4(lat),
                lon: round4(lon),
                alt_m: round1(alt_m),
                temp_c,
                obs_kt,
                obs_deg,
                ecmwf_kt: None,
                ecmwf_deg: None,
                gfs_kt: None,
                gfs_deg: None,
                err_ecmwf_kt: None,
                err_gfs_kt: None,
                rx_count: Some(rx_count),
                snr,
            });
        }

        let is_high_alt = max_alt >= 3000.0
            || (max_alt >= 1500.0
                && (modulation.to_ascii_uppercase().contains("WSPR")
                    || modulation.to_ascii_uppercase().contains("HORUS")));
        if !is_high_alt || pts.is_empty() {
            continue;
        }

        let mut clean: Vec<TrackPoint> = Vec::with_capacity(pts.len());
        for pt in pts {
            if let Some(prev) = clean.last() {
                let dt = (pt.ts - prev.ts).max(1) as f64;
                let dist_m = haversine_km(prev.lat, prev.lon, pt.lat, pt.lon) * 1000.0;
                if dist_m / dt > 130.0 && dist_m > 150_000.0 {
                    continue;
                }
            }
            clean.push(pt);
        }
        if clean.is_empty() {
            continue;
        }

        let mut sampled = downsample_points(clean, 200);
        enrich_track_drift(&mut sampled);

        let max_rx_km = last_uploaders
            .iter()
            .filter_map(|u| u.dist_km)
            .fold(None, |acc: Option<f64>, x| {
                Some(acc.map_or(x, |m| m.max(x)))
            });

        let slug = sanitize_id(&callsign);
        balloons.push(RawBalloon {
            id: callsign.clone(),
            slug,
            callsign,
            source: "sondehub".to_string(),
            modulation,
            alt_source: "telemetry".to_string(),
            hardware_type,
            software_name,
            detail,
            comment,
            batt_v,
            sats,
            power_dbm: None,
            days_aloft,
            launch_date,
            frequency_mhz,
            rx_count,
            max_rx_km,
            snr: last_snr,
            uploaders: last_uploaders,
            points: sampled,
        });
    }

    Ok((balloons, raw_count))
}

/// Build a compact vertical sounding profile (up to 18 altitude bins sorted 0 -> peak) from radiosonde fixes.
fn build_vertical_profile(records: &[(i64, f64, &Value)]) -> Vec<SoundingLevel> {
    if records.is_empty() {
        return Vec::new();
    }
    let mut by_bin: HashMap<i32, SoundingLevel> = HashMap::new();
    for &(_, alt_m, rec) in records {
        let bin = (alt_m / 1800.0).round() as i32; // ~1.8 km vertical layers -> ~18 levels up to 33 km
        let entry = SoundingLevel {
            alt_m: round1(alt_m),
            temp_c: as_f64_flex(rec.get("temp"))
                .filter(|t| (-100.0..=55.0).contains(t))
                .map(round1),
            humidity_pct: as_f64_flex(rec.get("humidity"))
                .filter(|h| (0.0..=105.0).contains(h))
                .map(round1),
            pressure_hpa: as_f64_flex(rec.get("pressure"))
                .filter(|p| (1.0..=1080.0).contains(p))
                .map(round1),
            wind_kt: as_f64_flex(rec.get("vel_h"))
                .filter(|s| (0.0..=140.0).contains(s))
                .map(|s| round1(s * MS_TO_KT)),
            wind_deg: as_f64_flex(rec.get("heading"))
                .filter(|h| (0.0..=360.0).contains(h))
                .map(round1),
        };
        // Prefer record with temperature + wind populated
        let score = entry.temp_c.is_some() as u8 + entry.wind_kt.is_some() as u8;
        let replace = by_bin
            .get(&bin)
            .map(|existing| {
                let es = existing.temp_c.is_some() as u8 + existing.wind_kt.is_some() as u8;
                score >= es
            })
            .unwrap_or(true);
        if replace {
            by_bin.insert(bin, entry);
        }
    }
    let mut out: Vec<SoundingLevel> = by_bin.into_values().collect();
    out.sort_by(|a, b| {
        a.alt_m
            .partial_cmp(&b.alt_m)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

pub async fn fetch_radiosondes(
    client: &Client,
    now_ts: i64,
) -> Result<(Vec<SondeSummary>, usize), SondeHubError> {
    let url = "https://api.v2.sondehub.org/sondes/telemetry?duration=1d";
    let resp = client.get(url).send().await?.error_for_status()?;
    let root: HashMap<String, HashMap<String, Value>> = resp.json().await?;
    let raw_count = root.len();

    let mut out = Vec::with_capacity(root.len());
    for (serial, recs) in root {
        let mut valid_recs: Vec<(i64, f64, &Value)> = Vec::with_capacity(recs.len());
        let mut max_alt: f64 = 0.0;
        let mut latest_ts: i64 = i64::MIN;
        let mut latest_rec: Option<(i64, String, &Value)> = None;
        let mut best_jet_rec: Option<(f64, i64, String, &Value)> = None;

        for (ts_key, v) in &recs {
            let parsed_dt = parse_ts(v.get("datetime"))
                .or_else(|| parse_ts(v.get("time_received")))
                .or_else(|| {
                    DateTime::parse_from_rfc3339(ts_key).ok().map(|d| {
                        let u = d.with_timezone(&Utc);
                        (
                            u.timestamp(),
                            u.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                        )
                    })
                });
            let Some((ts, iso)) = parsed_dt else {
                continue;
            };
            if ts > now_ts + 900 {
                continue;
            }
            let Some(lat) = as_f64_flex(v.get("lat")) else {
                continue;
            };
            let Some(lon) = as_f64_flex(v.get("lon")) else {
                continue;
            };
            if lat.abs() > 90.0 || lon.abs() > 180.0 {
                continue;
            }
            let alt = as_f64_flex(v.get("alt")).unwrap_or(0.0);
            if !(-500.0..=48_000.0).contains(&alt) {
                continue;
            }
            valid_recs.push((ts, alt, v));
            if alt > max_alt {
                max_alt = alt;
            }
            if ts > latest_ts {
                latest_ts = ts;
                latest_rec = Some((ts, iso.clone(), v));
            }
            let vh_ok = as_f64_flex(v.get("vel_h"))
                .map(|x| (1.0..=95.0).contains(&x))
                .unwrap_or(false);
            let vv_ok = as_f64_flex(v.get("vel_v"))
                .map(|x| x.abs() <= 18.0)
                .unwrap_or(true);
            if (8000.0..=15_500.0).contains(&alt)
                && vh_ok
                && vv_ok
                && as_f64_flex(v.get("heading")).is_some()
            {
                let dist_to_jet = (alt - 11_500.0).abs();
                if best_jet_rec
                    .as_ref()
                    .map(|(d, _, _, _)| dist_to_jet < *d)
                    .unwrap_or(true)
                {
                    best_jet_rec = Some((dist_to_jet, ts, iso, v));
                }
            }
        }

        let Some((ts, iso, rec)) = latest_rec else {
            warn!(serial = %serial, "skipping radiosonde without valid fix");
            continue;
        };
        // Use latest fix for position/phase; only score upper-air wind if we have a clean 8-15.5 km fix
        let (wind_rec, wind_alt_m, wind_ts) = match best_jet_rec {
            Some((_, wts, _, wr)) => (wr, as_f64_flex(wr.get("alt")).map(round1), Some(wts)),
            None => (rec, None, None),
        };

        let lat = as_f64_flex(rec.get("lat")).unwrap_or(0.0);
        let lon = as_f64_flex(rec.get("lon")).unwrap_or(0.0);
        let alt_m = as_f64_flex(rec.get("alt")).unwrap_or(0.0);
        let vel_v_ms = as_f64_flex(rec.get("vel_v")).map(round1);

        let phase = match vel_v_ms {
            Some(vv) if vv > 1.2 => "ascending",
            Some(vv) if vv < -1.5 && alt_m > 1200.0 => "descending",
            Some(vv) if vv.abs() <= 1.2 && alt_m > 8000.0 => "burst_float",
            _ if alt_m < 1500.0 && max_alt > 5000.0 => "landed",
            _ if alt_m > 1500.0 => "airborne",
            _ => "surface",
        };

        let temp_c = as_f64_flex(rec.get("temp"))
            .filter(|t| (-100.0..=60.0).contains(t))
            .map(round1);
        let humidity_pct = as_f64_flex(rec.get("humidity"))
            .filter(|h| (0.0..=105.0).contains(h))
            .map(round1);
        let pressure_hpa = as_f64_flex(rec.get("pressure"))
            .filter(|p| (1.0..=1080.0).contains(p))
            .map(round1);
        let obs_kt = as_f64_flex(wind_rec.get("vel_h"))
            .filter(|s| (0.0..=140.0).contains(s))
            .map(|s| round1(s * MS_TO_KT));
        let obs_deg = as_f64_flex(wind_rec.get("heading"))
            .filter(|h| (0.0..=360.0).contains(h))
            .map(round1);
        let manufacturer =
            as_str_clean(rec.get("manufacturer"), 40).unwrap_or_else(|| "Unknown".into());
        let sonde_type = as_str_clean(rec.get("subtype"), 40)
            .or_else(|| as_str_clean(rec.get("type"), 40))
            .unwrap_or_else(|| "Sonde".into());
        let board_hw = as_str_clean(rec.get("rs41_mainboard"), 32);
        let fw_version = as_str_clean(rec.get("rs41_mainboard_fw"), 32);
        let sats = as_u32_flex(rec.get("sats"));
        let batt_v = as_f64_flex(rec.get("batt")).map(round2);
        let frequency_mhz = as_f64_flex(rec.get("tx_frequency"))
            .or_else(|| as_f64_flex(rec.get("frequency")))
            .map(round4);
        let snr = as_f64_flex(rec.get("snr")).map(round1);
        let uploader =
            as_str_clean(rec.get("uploader_callsign"), 40).unwrap_or_else(|| "unknown".into());
        let uploader_antenna = as_str_clean(rec.get("uploader_antenna"), 80);
        let software_name = as_str_clean(rec.get("software_name"), 40);
        let uploaders = extract_uploaders(rec, lat, lon);
        let (zone, sparse) = planetary_zone(lat, lon);
        let profile = build_vertical_profile(&valid_recs);

        let age_min = ((now_ts - ts) / 60).max(0);
        out.push(SondeSummary {
            id: format!("SONDE-{}", serial),
            serial,
            manufacturer,
            sonde_type,
            board_hw,
            fw_version,
            phase: phase.to_string(),
            locator: latlon_to_maidenhead(lat, lon),
            lat: round4(lat),
            lon: round4(lon),
            alt_m: round1(alt_m),
            max_alt_m: round1(max_alt),
            vel_v_ms,
            temp_c,
            humidity_pct,
            pressure_hpa,
            obs_kt,
            obs_deg,
            wind_alt_m,
            wind_ts,
            sats,
            batt_v,
            frequency_mhz,
            snr,
            datetime: iso,
            ts,
            age_min,
            uploader,
            uploader_antenna,
            software_name,
            uploaders,
            zone: zone.to_string(),
            sparse_corridor: sparse,
            models: ModelComparison::default(),
            fix_count: valid_recs.len(),
            profile,
        });
    }

    out.sort_by_key(|a| std::cmp::Reverse(a.ts));
    Ok((out, raw_count))
}
