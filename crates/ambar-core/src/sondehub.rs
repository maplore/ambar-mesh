use std::collections::HashMap;

use chrono::{DateTime, Utc};
use reqwest::Client;
use serde_json::Value;
use thiserror::Error;
use tracing::warn;

use crate::geo::{
    haversine_km, is_physically_reachable, latlon_to_maidenhead, maidenhead_to_latlon,
    planetary_zone, round1, round2, round4, sanitize_id, track_to_uv, uv_to_wind, wrap_lon,
    MAX_PHYSICAL_SPEED_MS, MS_TO_KT,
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
        .split('#')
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

/// Partition interleaved observations sharing one callsign into physically reachable
/// kinematic tracks (`<= 250 kt` + `grid_grace_km`), preventing multi-balloon callsigns
/// from being merged into impossible teleporting tracks.
pub fn split_kinematic_tracks(
    mut pts: Vec<TrackPoint>,
    grid_grace_km: f64,
) -> Vec<Vec<TrackPoint>> {
    if pts.is_empty() {
        return Vec::new();
    }
    pts.sort_by_key(|p| p.ts);
    let mut tracks: Vec<Vec<TrackPoint>> = Vec::new();

    for pt in pts {
        let mut best_idx: Option<usize> = None;
        let mut best_dist = f64::INFINITY;

        for (idx, tr) in tracks.iter().enumerate() {
            let last = tr.last().unwrap();
            if pt.ts < last.ts {
                continue;
            }
            if !is_physically_reachable(
                last.lat,
                last.lon,
                last.ts,
                pt.lat,
                pt.lon,
                pt.ts,
                grid_grace_km,
            ) {
                continue;
            }
            let d = haversine_km(last.lat, last.lon, pt.lat, pt.lon);
            if d < best_dist {
                best_dist = d;
                best_idx = Some(idx);
            }
        }

        if let Some(idx) = best_idx {
            let tr = &mut tracks[idx];
            let last = tr.last_mut().unwrap();
            if pt.ts - last.ts < 60 && best_dist <= grid_grace_km {
                // Merge duplicate reception within 60 seconds on the same craft
                let prev_temp = last.temp_c;
                let prev_obs_kt = last.obs_kt;
                let prev_obs_deg = last.obs_deg;
                let prev_snr = last.snr;
                *last = pt;
                if last.temp_c.is_none() {
                    last.temp_c = prev_temp;
                }
                if last.obs_kt.is_none() {
                    last.obs_kt = prev_obs_kt;
                }
                if last.obs_deg.is_none() {
                    last.obs_deg = prev_obs_deg;
                }
                if last.snr.is_none() {
                    last.snr = prev_snr;
                }
            } else {
                tr.push(pt);
            }
        } else {
            tracks.push(vec![pt]);
        }
    }

    // Drop isolated 1-point noise spikes when genuine multi-fix tracks exist
    let has_substantial = tracks.iter().any(|t| t.len() >= 4);
    if has_substantial && tracks.len() > 1 {
        tracks.retain(|t| t.len() >= 2);
    }
    tracks.sort_by_key(|b| std::cmp::Reverse(b.len()));
    tracks
}

/// Detect whether track coordinates are snapped to 6-character Maidenhead grid centers
/// (~3.2 km 1-sigma quantization) vs full GPS coordinates (~0.25 km).
pub fn detect_pos_precision_km(pts: &[TrackPoint], modulation: &str) -> f64 {
    if modulation.to_ascii_uppercase().contains("WSPR") {
        return 3.2;
    }
    if pts.is_empty() {
        return 3.2;
    }
    let mut snapped = 0usize;
    for p in pts {
        let loc = latlon_to_maidenhead(p.lat, p.lon);
        if let Some((qlat, qlon)) = maidenhead_to_latlon(&loc) {
            if (p.lat - qlat).abs() <= 0.005 && (p.lon - qlon).abs() <= 0.006 {
                snapped += 1;
            }
        }
    }
    if (snapped as f64) / (pts.len() as f64) >= 0.6 {
        3.2
    } else {
        0.25
    }
}

/// Fit an antimeridian-safe local tangent-plane OLS linear track velocity `(vx_ms, vy_ms)`
/// and formal 1-sigma speed uncertainty `sigma_kt` across `slice`.
pub fn fit_segment_velocity_ols(
    slice: &[TrackPoint],
    sigma_pos_km: f64,
) -> Option<(f64, f64, f64)> {
    let n = slice.len();
    if n < 2 {
        return None;
    }
    let first = &slice[0];
    let last = &slice[n - 1];
    let span_s = (last.ts - first.ts) as f64;
    if !(120.0..=28_800.0).contains(&span_s) {
        return None;
    }
    let lat_ref = 0.5 * (first.lat + last.lat);
    let mut dlon_span = last.lon - first.lon;
    if dlon_span > 180.0 {
        dlon_span -= 360.0;
    } else if dlon_span < -180.0 {
        dlon_span += 360.0;
    }
    let lon_ref = wrap_lon(first.lon + 0.5 * dlon_span);
    let m_per_deg_lat = 111_320.0;
    let m_per_deg_lon = m_per_deg_lat * lat_ref.to_radians().cos().abs().max(0.15);

    let t_mean = slice.iter().map(|p| p.ts as f64).sum::<f64>() / (n as f64);
    let mut xs = Vec::with_capacity(n);
    let mut ys = Vec::with_capacity(n);
    let mut dts = Vec::with_capacity(n);
    let mut x_mean = 0.0;
    let mut y_mean = 0.0;

    for p in slice {
        let dt = p.ts as f64 - t_mean;
        let x = wrap_lon(p.lon - lon_ref) * m_per_deg_lon;
        let y = (p.lat - lat_ref) * m_per_deg_lat;
        dts.push(dt);
        xs.push(x);
        ys.push(y);
        x_mean += x;
        y_mean += y;
    }
    x_mean /= n as f64;
    y_mean /= n as f64;

    let mut s_tt = 0.0;
    let mut s_tx = 0.0;
    let mut s_ty = 0.0;
    for k in 0..n {
        let dt = dts[k];
        s_tt += dt * dt;
        s_tx += dt * (xs[k] - x_mean);
        s_ty += dt * (ys[k] - y_mean);
    }
    if s_tt <= 1.0 {
        return None;
    }
    let vx = s_tx / s_tt;
    let vy = s_ty / s_tt;
    let spd_ms = vx.hypot(vy);
    if !spd_ms.is_finite() || spd_ms > MAX_PHYSICAL_SPEED_MS {
        return None;
    }

    // 1-sigma velocity uncertainty combining quantization geometry + OLS residuals
    let sigma_pos_m = sigma_pos_km * 1000.0;
    let se_quant_ms = sigma_pos_m / s_tt.sqrt();
    // Conservative floor accounting for correlated grid-cell dwelling between adjacent fixes
    let se_floor_ms = (2.0_f64.sqrt() * sigma_pos_m / span_s) * 0.65;
    let se_resid_ms = if n >= 3 {
        let mut rss = 0.0;
        for k in 0..n {
            let ex = (xs[k] - x_mean) - vx * dts[k];
            let ey = (ys[k] - y_mean) - vy * dts[k];
            rss += ex * ex + ey * ey;
        }
        (rss / (2.0 * (n - 2) as f64 * s_tt)).sqrt()
    } else {
        0.0
    };

    let sigma_kt = se_quant_ms.max(se_floor_ms).max(se_resid_ms) * MS_TO_KT;
    Some((vx, vy, sigma_kt.max(0.2)))
}

/// Compute observed drift winds across a telemetry track using a 90–180 minute OLS
/// fitted track window (for 6-char Maidenhead positions) or 20–90 min (for true GPS),
/// storing exact baseline, segment endpoints, and 1-sigma speed uncertainty.
pub fn enrich_track_drift(pts: &mut [TrackPoint]) {
    if pts.is_empty() {
        return;
    }
    let detected = pts
        .iter()
        .find_map(|p| p.pos_precision_km)
        .unwrap_or_else(|| detect_pos_precision_km(pts, ""));
    for p in pts.iter_mut() {
        if p.pos_precision_km.is_none() {
            p.pos_precision_km = Some(detected);
        }
    }

    let is_grid = detected >= 1.0;
    let min_preferred_s: i64 = if is_grid { 5400 } else { 1200 }; // 90 min for Maidenhead, 20 min for GPS
    let target_s: i64 = if is_grid { 9000 } else { 3600 }; // 150 min ideal, up to 180 min
    let max_window_s: i64 = if is_grid { 10_800 } else { 7200 }; // 180 min cap
    let min_fallback_s: i64 = if is_grid { 2400 } else { 480 };

    // Pre-snapshot immutable positions so updates to pts[i] never interfere with earlier indices
    let snap: Vec<TrackPoint> = pts.to_vec();

    for i in 1..snap.len() {
        let curr = &snap[i];

        // Find the earliest continuous index within `max_window_s` aiming for `target_s` (90–180 min)
        let mut preferred_start: Option<usize> = None;
        let mut fallback_start: Option<usize> = None;

        let mut j = i;
        while j > 0 {
            let next_pt = &snap[j];
            let prev_pt = &snap[j - 1];
            // Break if there is an unphysical jump or >3h gap inside the window
            if next_pt.ts - prev_pt.ts > 10_800
                || !is_physically_reachable(
                    prev_pt.lat,
                    prev_pt.lon,
                    prev_pt.ts,
                    next_pt.lat,
                    next_pt.lon,
                    next_pt.ts,
                    (detected * 8.0).max(25.0),
                )
            {
                break;
            }
            j -= 1;
            let dt = curr.ts - snap[j].ts;
            if dt > max_window_s {
                break;
            }
            if dt >= min_preferred_s {
                // Keep extending until we reach or cross target_s (~150 min), never exceeding 180 min
                preferred_start = Some(j);
                if dt >= target_s {
                    break;
                }
            } else if dt >= min_fallback_s {
                let d_km = haversine_km(snap[j].lat, snap[j].lon, curr.lat, curr.lon);
                if (!is_grid && d_km >= 2.5) || (is_grid && d_km >= 20.0) {
                    fallback_start = Some(j);
                }
            }
        }

        let start_idx = preferred_start.or(fallback_start);
        if let Some(s_idx) = start_idx {
            let slice = &snap[s_idx..=i];
            if let Some((vx, vy, sigma_kt)) = fit_segment_velocity_ols(slice, detected) {
                let (spd_ms, heading_to, _) = uv_to_wind(vx, vy);
                let dist_km = haversine_km(slice[0].lat, slice[0].lon, curr.lat, curr.lon);
                if dist_km >= 0.5 || spd_ms * MS_TO_KT >= 1.0 {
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

            pts.push(TrackPoint {
                ts,
                iso,
                lat: round4(lat),
                lon: round4(lon),
                alt_m: round1(alt_m),
                temp_c,
                obs_kt,
                obs_deg,
                obs_uncertainty_kt: None,
                obs_baseline_min: None,
                obs_from_ts: None,
                obs_from_lat: None,
                obs_from_lon: None,
                pos_precision_km: None,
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

        // Split shared callsigns into physically reachable tracks (<= 250 kt)
        let split_tracks = split_kinematic_tracks(pts, 25.0);
        let multi = split_tracks.len() > 1;

        for (t_idx, track_pts) in split_tracks.into_iter().enumerate() {
            if track_pts.is_empty() {
                continue;
            }
            let pos_prec = detect_pos_precision_km(&track_pts, &modulation);
            let mut sampled = downsample_points(track_pts, 200);
            for p in &mut sampled {
                p.pos_precision_km = Some(pos_prec);
            }
            enrich_track_drift(&mut sampled);

            let max_rx_km = last_uploaders
                .iter()
                .filter_map(|u| u.dist_km)
                .fold(None, |acc: Option<f64>, x| {
                    Some(acc.map_or(x, |m| m.max(x)))
                });

            let id = if multi {
                format!("{}#{}", callsign, t_idx + 1)
            } else {
                callsign.clone()
            };
            let slug = sanitize_id(&id);
            balloons.push(RawBalloon {
                id,
                slug,
                callsign: callsign.clone(),
                source: "sondehub".to_string(),
                modulation: modulation.clone(),
                alt_source: "telemetry".to_string(),
                hardware_type: hardware_type.clone(),
                software_name: software_name.clone(),
                detail: detail.clone(),
                comment: comment.clone(),
                batt_v,
                sats,
                power_dbm: None,
                days_aloft,
                launch_date: launch_date.clone(),
                frequency_mhz,
                rx_count,
                max_rx_km,
                snr: last_snr,
                uploaders: last_uploaders.clone(),
                points: sampled,
            });
        }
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
        let bin = (alt_m / 1800.0).round() as i32;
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
        let mut latest_rec: Option<(i64, String, &Value)> = None;
        let mut max_alt: f64 = 0.0;
        // Prefer clean ascending 8–15.5 km fix (zero parachute swing); fall back to any clean 8–15.5 km fix
        let mut best_asc_jet: Option<(f64, i64, &Value)> = None;
        let mut best_any_jet: Option<(f64, i64, &Value)> = None;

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
            let Some(lat) = as_f64_flex(v.get("lat")) else {
                continue;
            };
            let Some(lon) = as_f64_flex(v.get("lon")) else {
                continue;
            };
            if lat.abs() > 90.0 || lon.abs() > 180.0 || (lat.abs() < 1e-4 && lon.abs() < 1e-4) {
                continue;
            }
            let alt = as_f64_flex(v.get("alt")).unwrap_or(0.0);
            if !(-500.0..=45_000.0).contains(&alt) {
                continue;
            }
            if alt > max_alt {
                max_alt = alt;
            }
            valid_recs.push((ts, alt, v));
            if latest_rec.as_ref().map(|(t, _, _)| ts > *t).unwrap_or(true) {
                latest_rec = Some((ts, iso, v));
            }
            let vh_ok = as_f64_flex(v.get("vel_h"))
                .map(|x| (0.0..=140.0).contains(&x))
                .unwrap_or(false);
            let vel_v = as_f64_flex(v.get("vel_v"));
            let vv_ok = vel_v.map(|x| x.abs() <= 18.0).unwrap_or(true);
            let is_asc = vel_v.map(|x| (0.5..=14.0).contains(&x)).unwrap_or(false);
            if (8000.0..=15_500.0).contains(&alt)
                && vh_ok
                && vv_ok
                && as_f64_flex(v.get("heading")).is_some()
            {
                let dist_to_jet = (alt - 11_500.0).abs();
                if is_asc
                    && best_asc_jet
                        .as_ref()
                        .map(|(d, _, _)| dist_to_jet < *d)
                        .unwrap_or(true)
                {
                    best_asc_jet = Some((dist_to_jet, ts, v));
                }
                if best_any_jet
                    .as_ref()
                    .map(|(d, _, _)| dist_to_jet < *d)
                    .unwrap_or(true)
                {
                    best_any_jet = Some((dist_to_jet, ts, v));
                }
            }
        }

        let Some((ts, iso, rec)) = latest_rec else {
            warn!(serial = %serial, "skipping radiosonde without valid fix");
            continue;
        };

        // Part 1.3: Extract BOTH wind vector AND exact (wind_lat, wind_lon, wind_alt_m, wind_pressure_hpa, wind_ts)
        // from the verified 8–15.5 km upper-air fix — NEVER from the landing position!
        let best_jet = best_asc_jet.or(best_any_jet);
        let (
            obs_kt,
            obs_deg,
            wind_lat,
            wind_lon,
            wind_alt_m,
            wind_pressure_hpa,
            wind_ts,
            wind_zone,
            wind_sparse_corridor,
        ) = match best_jet {
            Some((_, wts, wr)) => {
                let c_lat = as_f64_flex(wr.get("lat")).unwrap_or(0.0);
                let c_lon = as_f64_flex(wr.get("lon")).unwrap_or(0.0);
                let c_alt = as_f64_flex(wr.get("alt")).unwrap_or(11_500.0);
                let c_asc = as_f64_flex(wr.get("vel_v"))
                    .map(|v| v > 0.5)
                    .unwrap_or(false);

                // Vector-average clean fixes within +/-45s & +/-350m around the center fix
                // to filter 1-second balloon-pendulum Doppler noise (matching WMO 60s BUFR winds)
                let (mut su, mut sv, mut slat, mut slon, mut salt, mut spres, mut sts) =
                    (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
                let (mut n_w, mut n_p) = (0usize, 0usize);
                for &(rts, ralt, rv) in &valid_recs {
                    if (rts - wts).abs() > 45 || (ralt - c_alt).abs() > 350.0 {
                        continue;
                    }
                    if c_asc
                        && !as_f64_flex(rv.get("vel_v"))
                            .map(|v| v > 0.2)
                            .unwrap_or(false)
                    {
                        continue;
                    }
                    let (Some(vh), Some(hdg), Some(rlat), Some(rlon)) = (
                        as_f64_flex(rv.get("vel_h")).filter(|s| (0.0..=140.0).contains(s)),
                        as_f64_flex(rv.get("heading")).filter(|h| (0.0..=360.0).contains(h)),
                        as_f64_flex(rv.get("lat")),
                        as_f64_flex(rv.get("lon")),
                    ) else {
                        continue;
                    };
                    let (u, v) = track_to_uv(vh, hdg);
                    su += u;
                    sv += v;
                    slat += rlat;
                    slon += c_lon + wrap_lon(rlon - c_lon);
                    salt += ralt;
                    sts += rts as f64;
                    n_w += 1;
                    if let Some(p) =
                        as_f64_flex(rv.get("pressure")).filter(|p| (50.0..=500.0).contains(p))
                    {
                        spres += p;
                        n_p += 1;
                    }
                }

                let (wkt, wdeg, wlat, wlon, walt, wpres, avg_ts) = if n_w > 0 {
                    let nf = n_w as f64;
                    let (spd_ms, hdg, _) = uv_to_wind(su / nf, sv / nf);
                    (
                        Some(round1(spd_ms * MS_TO_KT)),
                        Some(round1(hdg)),
                        Some(round4(slat / nf)),
                        Some(round4(wrap_lon(slon / nf))),
                        Some(round1(salt / nf)),
                        if n_p > 0 {
                            Some(round1(spres / n_p as f64))
                        } else {
                            None
                        },
                        (sts / nf).round() as i64,
                    )
                } else {
                    (
                        as_f64_flex(wr.get("vel_h"))
                            .filter(|s| (0.0..=140.0).contains(s))
                            .map(|s| round1(s * MS_TO_KT)),
                        as_f64_flex(wr.get("heading"))
                            .filter(|h| (0.0..=360.0).contains(h))
                            .map(round1),
                        Some(round4(c_lat)),
                        Some(round4(c_lon)),
                        Some(round1(c_alt)),
                        as_f64_flex(wr.get("pressure"))
                            .filter(|p| (50.0..=500.0).contains(p))
                            .map(round1),
                        wts,
                    )
                };
                let (wz, wsp) = match (wlat, wlon) {
                    (Some(a), Some(b)) => {
                        let (z, sp) = planetary_zone(a, b);
                        (Some(z.to_string()), Some(sp))
                    }
                    _ => (None, None),
                };
                (wkt, wdeg, wlat, wlon, walt, wpres, Some(avg_ts), wz, wsp)
            }
            None => (None, None, None, None, None, None, None, None, None),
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
        let age_min = ((now_ts - ts) / 60).max(0);
        // Part 4: Honestly separate currently airborne soundings from landed/finished ones
        let airborne = !matches!(phase, "landed" | "surface") && age_min <= 45;

        let temp_c = as_f64_flex(rec.get("temp"))
            .filter(|t| (-100.0..=60.0).contains(t))
            .map(round1);
        let humidity_pct = as_f64_flex(rec.get("humidity"))
            .filter(|h| (0.0..=105.0).contains(h))
            .map(round1);
        let pressure_hpa = as_f64_flex(rec.get("pressure"))
            .filter(|p| (1.0..=1080.0).contains(p))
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

        out.push(SondeSummary {
            id: format!("SONDE-{}", serial),
            serial,
            manufacturer,
            sonde_type,
            board_hw,
            fw_version,
            phase: phase.to_string(),
            airborne,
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
            wind_lat,
            wind_lon,
            wind_alt_m,
            wind_pressure_hpa,
            wind_ts,
            wind_zone,
            wind_sparse_corridor,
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

    // Part 4: Airborne first, then sorted by current altitude descending, then recency
    out.sort_by(|a, b| {
        b.airborne
            .cmp(&a.airborne)
            .then_with(|| {
                b.alt_m
                    .partial_cmp(&a.alt_m)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| b.ts.cmp(&a.ts))
    });
    Ok((out, raw_count))
}
