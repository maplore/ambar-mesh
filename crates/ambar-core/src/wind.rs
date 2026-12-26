use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use std::time::Duration;

use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use tracing::{info, warn};

use crate::advect::GlobalWindCube;
use crate::geo::{isa_pressure_hpa, met_wind_to_uv, round1, uv_to_wind, MS_TO_KT};
use crate::model::WindSample;

pub const LEVELS_HPA: [u16; 5] = [300, 250, 200, 150, 100];
pub const CUBE_LEVELS_HPA: [u16; 4] = [300, 250, 200, 150];

#[derive(Debug, Error)]
pub enum WindError {
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Open-Meteo response error: {0}")]
    Api(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedCellProfile {
    pub fetched_ts: i64,
    pub times_ts: Vec<i64>,
    pub u_levels: Vec<Vec<Option<f32>>>,
    pub v_levels: Vec<Vec<Option<f32>>>,
    pub t_250: Vec<Option<f32>>,
    pub t_200: Vec<Option<f32>>,
    pub t_150: Vec<Option<f32>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PointWindCache {
    /// key: "{model}:{lat_deg}:{lon_deg}" (1.0-deg bucket)
    pub cells: HashMap<String, CachedCellProfile>,
}

fn cell_coord(val: f64) -> i32 {
    val.round() as i32
}

fn cell_key(model: &str, lat_i: i32, lon_i: i32) -> String {
    format!("{}:{}:{}", model, lat_i, lon_i)
}

fn parse_om_time(s: &str) -> Option<i64> {
    let ndt = NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%dT%H:%M").ok()?;
    Some(Utc.from_utc_datetime(&ndt).timestamp())
}

fn extract_opt_f64_vec(hourly: &Value, key: &str) -> Vec<Option<f64>> {
    hourly
        .get(key)
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().map(|x| x.as_f64()).collect())
        .unwrap_or_default()
}

fn parse_retry_after(resp: &reqwest::Response) -> u64 {
    resp.headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(62)
        .clamp(5, 70)
}

fn parse_remaining_quota(resp: &reqwest::Response) -> Option<f64> {
    resp.headers()
        .get("x-ratelimit-remaining")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<f64>().ok())
}

impl PointWindCache {
    pub fn load(path: &Path) -> Self {
        if let Ok(bytes) = fs::read(path) {
            if let Ok(c) = serde_json::from_slice::<Self>(&bytes) {
                return c;
            }
        }
        Self::default()
    }

    pub fn save_atomic(&self, path: &Path) -> Result<(), WindError> {
        let tmp = path.with_extension("json.tmp");
        let bytes = serde_json::to_vec(self)?;
        fs::write(&tmp, bytes)?;
        fs::rename(tmp, path)?;
        Ok(())
    }

    pub fn prune(&mut self, now_ts: i64) {
        let cutoff = now_ts - 8 * 3600;
        self.cells.retain(|_, v| v.fetched_ts >= cutoff);
    }

    /// Ensure cached exact upper-air profiles for active balloon locations (1.0-deg cells).
    /// Immediately stops if Open-Meteo returns 429 so we never hammer rate limits.
    pub async fn ensure_points(
        &mut self,
        client: &Client,
        coords: &[(f64, f64)],
        now_ts: i64,
        ttl_secs: i64,
        allow_rate_wait: bool,
    ) -> (usize, usize) {
        let mut unique_cells: BTreeSet<(i32, i32)> = BTreeSet::new();
        for &(lat, lon) in coords {
            if lat.is_finite() && lon.is_finite() {
                unique_cells.insert((cell_coord(lat.clamp(-85.0, 85.0)), cell_coord(lon)));
            }
        }

        let mut cache_hits = 0usize;
        let mut http_reqs = 0usize;
        let mut rate_limited = false;

        let hourly_vars = "wind_speed_300hPa,wind_direction_300hPa,\
                           wind_speed_250hPa,wind_direction_250hPa,\
                           wind_speed_200hPa,wind_direction_200hPa,\
                           wind_speed_150hPa,wind_direction_150hPa,\
                           wind_speed_100hPa,wind_direction_100hPa,\
                           temperature_250hPa,temperature_200hPa,temperature_150hPa";

        for model in ["ecmwf_ifs025", "gfs_seamless"] {
            if rate_limited {
                break;
            }
            let mut missing: Vec<(i32, i32)> = Vec::new();
            for &(li, lo) in &unique_cells {
                let k = cell_key(model, li, lo);
                if let Some(c) = self.cells.get(&k) {
                    if now_ts - c.fetched_ts <= ttl_secs && !c.times_ts.is_empty() {
                        cache_hits += 1;
                        continue;
                    }
                }
                missing.push((li, lo));
            }
            if missing.is_empty() {
                continue;
            }
            info!(
                model = model,
                missing_cells = missing.len(),
                "fetching Open-Meteo balloon cells"
            );

            for chunk in missing.chunks(35) {
                let lats: Vec<String> = chunk.iter().map(|(la, _)| format!("{}.0", la)).collect();
                let lons: Vec<String> = chunk.iter().map(|(_, lo)| format!("{}.0", lo)).collect();
                let url = format!(
                    "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}&hourly={}&models={}&past_days=1&forecast_days=1&wind_speed_unit=ms&timezone=UTC",
                    lats.join(","),
                    lons.join(","),
                    hourly_vars,
                    model
                );

                let mut attempt = 0;
                loop {
                    attempt += 1;
                    http_reqs += 1;
                    match client.get(&url).send().await {
                        Ok(resp) if resp.status().is_success() => {
                            let rem = parse_remaining_quota(&resp);
                            if let Ok(val) = resp.json::<Value>().await {
                                let items: Vec<&Value> = if let Some(arr) = val.as_array() {
                                    arr.iter().collect()
                                } else {
                                    vec![&val]
                                };
                                for (&(li, lo), item) in chunk.iter().zip(items) {
                                    if let Some(prof) = parse_cell_profile(item, now_ts) {
                                        self.cells.insert(cell_key(model, li, lo), prof);
                                    }
                                }
                            }
                            if rem.map(|r| r < 40.0).unwrap_or(false) {
                                if allow_rate_wait {
                                    info!(
                                        remaining = rem.unwrap_or(0.0),
                                        "pausing 62s for Open-Meteo window reset"
                                    );
                                    tokio::time::sleep(Duration::from_secs(62)).await;
                                } else {
                                    rate_limited = true;
                                }
                            }
                            break;
                        }
                        Ok(resp) if resp.status().as_u16() == 429 => {
                            let wait_s = parse_retry_after(&resp);
                            if allow_rate_wait && attempt == 1 {
                                info!(
                                    model = model,
                                    wait_s = wait_s,
                                    "Open-Meteo 429, waiting for window reset"
                                );
                                tokio::time::sleep(Duration::from_secs(wait_s + 2)).await;
                                continue;
                            }
                            warn!(model = model, "Open-Meteo 429 — stopping point batch cleanly (cubes cover fallback)");
                            rate_limited = true;
                            break;
                        }
                        Ok(resp) => {
                            warn!(model = model, status = %resp.status(), "Open-Meteo HTTP error");
                            break;
                        }
                        Err(e) => {
                            warn!(model = model, err = %e, "Open-Meteo request failed");
                            break;
                        }
                    }
                }
                if rate_limited {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
        (cache_hits, http_reqs)
    }

    pub fn sample(
        &self,
        model: &str,
        ts: i64,
        lat: f64,
        lon: f64,
        alt_m: f64,
    ) -> Option<WindSample> {
        let k = cell_key(model, cell_coord(lat.clamp(-85.0, 85.0)), cell_coord(lon));
        let prof = self.cells.get(&k)?;
        if prof.times_ts.is_empty() {
            return None;
        }
        let (t0, t1, wt) = bracket_time(&prof.times_ts, ts);
        let p = isa_pressure_hpa(alt_m);
        let (l0, l1, wl) = bracket_level(&LEVELS_HPA, p);

        let uv_at = |l_idx: usize| -> Option<(f64, f64)> {
            let u0 = prof.u_levels[l_idx].get(t0).copied().flatten()? as f64;
            let v0 = prof.v_levels[l_idx].get(t0).copied().flatten()? as f64;
            if t0 == t1 {
                Some((u0, v0))
            } else {
                let u1 = prof.u_levels[l_idx]
                    .get(t1)
                    .copied()
                    .flatten()
                    .unwrap_or(u0 as f32) as f64;
                let v1 = prof.v_levels[l_idx]
                    .get(t1)
                    .copied()
                    .flatten()
                    .unwrap_or(v0 as f32) as f64;
                Some((u0 * (1.0 - wt) + u1 * wt, v0 * (1.0 - wt) + v1 * wt))
            }
        };

        let (u, v) = match (uv_at(l0), uv_at(l1)) {
            (Some((u0, v0)), Some((u1, v1))) if l0 != l1 => {
                (u0 * (1.0 - wl) + u1 * wl, v0 * (1.0 - wl) + v1 * wl)
            }
            (Some(uv), _) | (_, Some(uv)) => uv,
            (None, None) => return None,
        };

        let (spd_ms, heading_to, dir_from) = uv_to_wind(u, v);
        let temp_c = interp_temp(prof, t0, t1, wt, p).map(round1);

        Some(WindSample {
            speed_kt: round1(spd_ms * MS_TO_KT),
            dir_from_deg: round1(dir_from),
            heading_to_deg: round1(heading_to),
            temp_c,
            pressure_hpa: round1(p),
            source: Some(format!("open_meteo_1deg_{}", model)),
            grid_spacing_deg: Some(1.0),
            cycle_utc: None,
            path_averaged: Some(false),
        })
    }
}

fn bracket_time(times: &[i64], ts: i64) -> (usize, usize, f64) {
    if ts <= times[0] {
        return (0, 0, 0.0);
    }
    let last = times.len() - 1;
    if ts >= times[last] {
        return (last, last, 0.0);
    }
    for i in 0..last {
        if ts >= times[i] && ts <= times[i + 1] {
            let span = (times[i + 1] - times[i]).max(1) as f64;
            return (i, i + 1, ((ts - times[i]) as f64 / span).clamp(0.0, 1.0));
        }
    }
    (last, last, 0.0)
}

fn bracket_level(levels: &[u16], p: f64) -> (usize, usize, f64) {
    if p >= levels[0] as f64 {
        return (0, 0, 0.0);
    }
    let last = levels.len() - 1;
    if p <= levels[last] as f64 {
        return (last, last, 0.0);
    }
    for i in 0..last {
        let p_hi = levels[i] as f64;
        let p_lo = levels[i + 1] as f64;
        if p <= p_hi && p >= p_lo {
            let w = ((p.ln() - p_hi.ln()) / (p_lo.ln() - p_hi.ln())).clamp(0.0, 1.0);
            return (i, i + 1, w);
        }
    }
    (last, last, 0.0)
}

fn interp_temp(prof: &CachedCellProfile, t0: usize, t1: usize, wt: f64, p: f64) -> Option<f64> {
    let sample_vec = |vec: &[Option<f32>]| -> Option<f64> {
        let a = vec.get(t0).copied().flatten()? as f64;
        let b = vec.get(t1).copied().flatten().unwrap_or(a as f32) as f64;
        Some(a * (1.0 - wt) + b * wt)
    };
    let t250 = sample_vec(&prof.t_250);
    let t200 = sample_vec(&prof.t_200);
    let t150 = sample_vec(&prof.t_150);
    if p >= 250.0 {
        t250.or(t200)
    } else if p >= 200.0 {
        match (t250, t200) {
            (Some(a), Some(b)) => {
                let w =
                    ((p.ln() - 250.0_f64.ln()) / (200.0_f64.ln() - 250.0_f64.ln())).clamp(0.0, 1.0);
                Some(a * (1.0 - w) + b * w)
            }
            (a, b) => a.or(b),
        }
    } else if p >= 150.0 {
        match (t200, t150) {
            (Some(a), Some(b)) => {
                let w =
                    ((p.ln() - 200.0_f64.ln()) / (150.0_f64.ln() - 200.0_f64.ln())).clamp(0.0, 1.0);
                Some(a * (1.0 - w) + b * w)
            }
            (a, b) => a.or(b),
        }
    } else {
        t150.or(t200)
    }
}

fn parse_cell_profile(item: &Value, now_ts: i64) -> Option<CachedCellProfile> {
    let hourly = item.get("hourly")?;
    let times_arr = hourly.get("time")?.as_array()?;
    let times_ts: Vec<i64> = times_arr
        .iter()
        .filter_map(|v| parse_om_time(v.as_str()?))
        .collect();
    if times_ts.is_empty() {
        return None;
    }

    let mut u_levels = Vec::with_capacity(LEVELS_HPA.len());
    let mut v_levels = Vec::with_capacity(LEVELS_HPA.len());
    for lvl in LEVELS_HPA {
        let spds = extract_opt_f64_vec(hourly, &format!("wind_speed_{}hPa", lvl));
        let dirs = extract_opt_f64_vec(hourly, &format!("wind_direction_{}hPa", lvl));
        let mut us = Vec::with_capacity(times_ts.len());
        let mut vs = Vec::with_capacity(times_ts.len());
        for i in 0..times_ts.len() {
            match (
                spds.get(i).copied().flatten(),
                dirs.get(i).copied().flatten(),
            ) {
                (Some(s), Some(d)) => {
                    let (u, v) = met_wind_to_uv(s, d);
                    us.push(Some(u as f32));
                    vs.push(Some(v as f32));
                }
                _ => {
                    us.push(None);
                    vs.push(None);
                }
            }
        }
        u_levels.push(us);
        v_levels.push(vs);
    }

    let to_f32_vec = |k: &str| -> Vec<Option<f32>> {
        extract_opt_f64_vec(hourly, k)
            .into_iter()
            .map(|x| x.map(|f| f as f32))
            .collect()
    };

    Some(CachedCellProfile {
        fetched_ts: now_ts,
        times_ts,
        u_levels,
        v_levels,
        t_250: to_f32_vec("temperature_250hPa"),
        t_200: to_f32_vec("temperature_200hPa"),
        t_150: to_f32_vec("temperature_150hPa"),
    })
}

/// Load or refresh a 6-hourly 12-deg global 4-level wind cube (390 pts, 300/250/200/150 hPa,
/// past_days=1 + forecast_days=3, 3-hourly). Supports both `ecmwf_ifs025` and `gfs_seamless`.
/// Returns (cube, requests_made, refreshed_now).
pub async fn load_or_fetch_wind_cube(
    client: &Client,
    model: &str,
    cache_path: &Path,
    now_ts: i64,
    max_age_secs: i64,
    allow_fetch: bool,
    allow_rate_wait: bool,
) -> Result<(Option<GlobalWindCube>, usize, bool), WindError> {
    let cached: Option<GlobalWindCube> = fs::read(cache_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());

    if let Some(ref cube) = cached {
        if let Ok(dt) = DateTime::parse_from_rfc3339(&cube.fetched_utc) {
            let age = now_ts - dt.with_timezone(&Utc).timestamp();
            if age >= 0
                && age <= max_age_secs
                && !cube.times_ts.is_empty()
                && cube.levels_hpa.len() == CUBE_LEVELS_HPA.len()
            {
                return Ok((Some(cube.clone()), 0, false));
            }
        }
    }

    if !allow_fetch {
        return Ok((cached, 0, false));
    }

    info!(
        model = model,
        "refreshing 12-deg global 300/250/200/150 hPa wind cube"
    );
    let lat0 = -72.0;
    let lon0 = -180.0;
    let dlat = 12.0;
    let dlon = 12.0;
    let ny = 13usize; // -72 .. +72
    let nx = 30usize; // -180 .. +168

    let mut pts = Vec::with_capacity(ny * nx);
    for iy in 0..ny {
        let lat = lat0 + iy as f64 * dlat;
        for ix in 0..nx {
            let lon = lon0 + ix as f64 * dlon;
            pts.push((iy, ix, lat, lon));
        }
    }

    let hourly_vars = "wind_speed_300hPa,wind_direction_300hPa,\
                       wind_speed_250hPa,wind_direction_250hPa,\
                       wind_speed_200hPa,wind_direction_200hPa,\
                       wind_speed_150hPa,wind_direction_150hPa";

    let mut times_ts: Vec<i64> = Vec::new();
    let mut step_indices: Vec<usize> = Vec::new();
    let mut u_buf: Vec<f32> = Vec::new();
    let mut v_buf: Vec<f32> = Vec::new();
    let nl = CUBE_LEVELS_HPA.len();
    let mut reqs = 0usize;

    for chunk in pts.chunks(78) {
        let lats: Vec<String> = chunk.iter().map(|p| format!("{:.0}", p.2)).collect();
        let lons: Vec<String> = chunk.iter().map(|p| format!("{:.0}", p.3)).collect();
        let url = format!(
            "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}&hourly={}&models={}&past_days=1&forecast_days=3&wind_speed_unit=ms&timezone=UTC",
            lats.join(","),
            lons.join(","),
            hourly_vars,
            model
        );

        let mut attempt = 0;
        let val: Value = loop {
            attempt += 1;
            reqs += 1;
            let resp = client.get(&url).send().await?;
            if resp.status().as_u16() == 429 {
                let wait_s = parse_retry_after(&resp);
                if allow_rate_wait && attempt <= 2 {
                    info!(
                        model = model,
                        wait_s = wait_s,
                        "cube hit 429, waiting for Open-Meteo window"
                    );
                    tokio::time::sleep(Duration::from_secs(wait_s + 2)).await;
                    continue;
                }
                warn!(
                    model = model,
                    "cube refresh deferred due to Open-Meteo 429; keeping cached cube"
                );
                return Ok((cached, reqs, false));
            }
            let resp = resp.error_for_status()?;
            break resp.json::<Value>().await?;
        };

        let items: Vec<&Value> = if let Some(arr) = val.as_array() {
            arr.iter().collect()
        } else {
            vec![&val]
        };
        if items.len() != chunk.len() {
            return Err(WindError::Api(format!(
                "expected {} grid items, got {}",
                chunk.len(),
                items.len()
            )));
        }

        for (&(iy, ix, _, _), item) in chunk.iter().zip(items) {
            let Some(hourly) = item.get("hourly") else {
                continue;
            };
            if times_ts.is_empty() {
                let Some(tarr) = hourly.get("time").and_then(|t| t.as_array()) else {
                    return Err(WindError::Api("missing hourly.time".into()));
                };
                for (hi, tv) in tarr.iter().enumerate() {
                    if hi % 3 == 0 {
                        if let Some(ts) = tv.as_str().and_then(parse_om_time) {
                            step_indices.push(hi);
                            times_ts.push(ts);
                        }
                    }
                }
                let total = times_ts.len() * nl * ny * nx;
                u_buf = vec![0.0; total];
                v_buf = vec![0.0; total];
            }

            for (l_idx, lvl) in CUBE_LEVELS_HPA.iter().enumerate() {
                let spds = extract_opt_f64_vec(hourly, &format!("wind_speed_{}hPa", lvl));
                let dirs = extract_opt_f64_vec(hourly, &format!("wind_direction_{}hPa", lvl));
                for (t_idx, &hi) in step_indices.iter().enumerate() {
                    let s = spds.get(hi).copied().flatten().unwrap_or(0.0);
                    let d = dirs.get(hi).copied().flatten().unwrap_or(0.0);
                    let (u, v) = met_wind_to_uv(s, d);
                    let k = (((t_idx * nl + l_idx) * ny + iy) * nx) + ix;
                    u_buf[k] = u as f32;
                    v_buf[k] = v as f32;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    let cube = GlobalWindCube {
        fetched_utc: Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        model: model.to_string(),
        lat0,
        lon0,
        dlat,
        dlon,
        ny,
        nx,
        levels_hpa: CUBE_LEVELS_HPA.to_vec(),
        times_ts,
        u: u_buf,
        v: v_buf,
    };

    let tmp = cache_path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec(&cube)?)?;
    fs::rename(tmp, cache_path)?;

    Ok((Some(cube), reqs, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_log_pressure_bracket() {
        let (l0, l1, w) = bracket_level(&LEVELS_HPA, 250.0);
        assert_eq!(l0, 0);
        assert_eq!(l1, 1);
        assert!((w - 1.0).abs() < 1e-6);

        let (a0, a1, aw) = bracket_level(&LEVELS_HPA, 173.205);
        assert_eq!(a0, 2);
        assert_eq!(a1, 3);
        assert!((aw - 0.5).abs() < 1e-3);
    }
}
