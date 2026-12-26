use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};

use crate::geo::{isa_pressure_hpa, round1, round4, uv_to_wind, wrap_lon, MS_TO_KT};
use crate::model::{ForecastPoint, JetGrid};

/// Multi-level 3-day global wind cube cached on disk for jet animation + 48h RK2 advection.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlobalWindCube {
    pub fetched_utc: String,
    pub model: String,
    pub lat0: f64,
    pub lon0: f64,
    pub dlat: f64,
    pub dlon: f64,
    pub ny: usize,
    pub nx: usize,
    /// Pressure levels in descending hPa order: [300, 250, 200]
    pub levels_hpa: Vec<u16>,
    /// Unix timestamps (seconds) for each forecast time step (3-hourly)
    pub times_ts: Vec<i64>,
    /// Flattened [time_idx][level_idx][iy][ix]
    pub u: Vec<f32>,
    pub v: Vec<f32>,
}

impl GlobalWindCube {
    fn idx(&self, t: usize, l: usize, iy: usize, ix: usize) -> usize {
        let nl = self.levels_hpa.len();
        (((t * nl + l) * self.ny + iy) * self.nx) + ix
    }

    /// Bilinear spatial sample at fixed time index and level index.
    fn sample_tl(&self, t: usize, l: usize, lat: f64, lon: f64) -> (f64, f64) {
        let max_lat = self.lat0 + self.dlat * (self.ny - 1) as f64;
        let clat = lat.clamp(self.lat0, max_lat);
        let fy = (clat - self.lat0) / self.dlat;
        let iy0 = (fy.floor() as usize).min(self.ny - 1);
        let iy1 = (iy0 + 1).min(self.ny - 1);
        let wy = (fy - iy0 as f64).clamp(0.0, 1.0);

        let wlon = wrap_lon(lon);
        let mut fx = (wlon - self.lon0) / self.dlon;
        let nxf = self.nx as f64;
        while fx < 0.0 {
            fx += nxf;
        }
        fx %= nxf;
        let ix0 = (fx.floor() as usize) % self.nx;
        let ix1 = (ix0 + 1) % self.nx;
        let wx = (fx - ix0 as f64).clamp(0.0, 1.0);

        let sample_pair = |iy: usize, ix: usize| -> (f64, f64) {
            let k = self.idx(t, l, iy, ix);
            (self.u[k] as f64, self.v[k] as f64)
        };
        let (u00, v00) = sample_pair(iy0, ix0);
        let (u10, v10) = sample_pair(iy0, ix1);
        let (u01, v01) = sample_pair(iy1, ix0);
        let (u11, v11) = sample_pair(iy1, ix1);

        let u0 = u00 * (1.0 - wx) + u10 * wx;
        let u1 = u01 * (1.0 - wx) + u11 * wx;
        let v0 = v00 * (1.0 - wx) + v10 * wx;
        let v1 = v01 * (1.0 - wx) + v11 * wx;
        (u0 * (1.0 - wy) + u1 * wy, v0 * (1.0 - wy) + v1 * wy)
    }

    /// Log-pressure vertical + linear time + bilinear spatial interpolation of (u, v) m/s.
    pub fn sample_uv(&self, ts: i64, lat: f64, lon: f64, alt_m: f64) -> Option<(f64, f64)> {
        if self.times_ts.is_empty() || self.levels_hpa.is_empty() || self.ny < 2 || self.nx < 2 {
            return None;
        }
        // Time bracket
        let (t0, t1, wt) = if ts <= self.times_ts[0] {
            (0, 0, 0.0)
        } else if ts >= *self.times_ts.last().unwrap() {
            let last = self.times_ts.len() - 1;
            (last, last, 0.0)
        } else {
            let mut idx = 0usize;
            for i in 0..self.times_ts.len() - 1 {
                if ts >= self.times_ts[i] && ts <= self.times_ts[i + 1] {
                    idx = i;
                    break;
                }
            }
            let span = (self.times_ts[idx + 1] - self.times_ts[idx]).max(1) as f64;
            let w = ((ts - self.times_ts[idx]) as f64 / span).clamp(0.0, 1.0);
            (idx, idx + 1, w)
        };

        // Level bracket (levels_hpa descending, e.g. [300, 250, 200])
        let p = isa_pressure_hpa(alt_m);
        let (l0, l1, wl) = if p >= self.levels_hpa[0] as f64 {
            (0, 0, 0.0)
        } else if p <= *self.levels_hpa.last().unwrap() as f64 {
            let last = self.levels_hpa.len() - 1;
            (last, last, 0.0)
        } else {
            let mut idx = 0usize;
            for i in 0..self.levels_hpa.len() - 1 {
                if p <= self.levels_hpa[i] as f64 && p >= self.levels_hpa[i + 1] as f64 {
                    idx = i;
                    break;
                }
            }
            let p_hi = (self.levels_hpa[idx] as f64).ln();
            let p_lo = (self.levels_hpa[idx + 1] as f64).ln();
            let w = ((p.ln() - p_hi) / (p_lo - p_hi)).clamp(0.0, 1.0);
            (idx, idx + 1, w)
        };

        let sample_at_t = |ti: usize| -> (f64, f64) {
            let (u0, v0) = self.sample_tl(ti, l0, lat, lon);
            if l0 == l1 {
                (u0, v0)
            } else {
                let (u1, v1) = self.sample_tl(ti, l1, lat, lon);
                (u0 * (1.0 - wl) + u1 * wl, v0 * (1.0 - wl) + v1 * wl)
            }
        };

        let (ua, va) = sample_at_t(t0);
        if t0 == t1 {
            Some((ua, va))
        } else {
            let (ub, vb) = sample_at_t(t1);
            Some((ua * (1.0 - wt) + ub * wt, va * (1.0 - wt) + vb * wt))
        }
    }

    /// Export a single-level snapshot (default 250 hPa) closest to `now_ts` for the live map jet layer.
    pub fn export_jet_grid(&self, now_ts: i64, target_hpa: u16) -> Option<JetGrid> {
        if self.times_ts.is_empty() {
            return None;
        }
        let l_idx = self
            .levels_hpa
            .iter()
            .position(|&p| p == target_hpa)
            .unwrap_or(0);
        let t_idx = self
            .times_ts
            .iter()
            .enumerate()
            .min_by_key(|(_, &ts)| (ts - now_ts).abs())
            .map(|(i, _)| i)
            .unwrap_or(0);

        let n = self.ny * self.nx;
        let mut u_out = Vec::with_capacity(n);
        let mut v_out = Vec::with_capacity(n);
        let mut max_spd: f32 = 0.0;
        for iy in 0..self.ny {
            for ix in 0..self.nx {
                let k = self.idx(t_idx, l_idx, iy, ix);
                let u = self.u[k];
                let v = self.v[k];
                let spd = (u * u + v * v).sqrt() * (MS_TO_KT as f32);
                if spd > max_spd {
                    max_spd = spd;
                }
                u_out.push((u * 10.0).round() / 10.0);
                v_out.push((v * 10.0).round() / 10.0);
            }
        }
        let valid_dt: DateTime<Utc> = Utc
            .timestamp_opt(self.times_ts[t_idx], 0)
            .single()
            .unwrap_or_else(Utc::now);

        Some(JetGrid {
            generated_utc: Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            valid_utc: valid_dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            cycle_utc: None,
            model: self.model.clone(),
            source: Some("open_meteo_12deg_visual_cube".to_string()),
            grid_spacing_deg: Some(self.dlat.abs()),
            purpose: Some("12° visual grid (globe animation only)".to_string()),
            level_hpa: self.levels_hpa[l_idx],
            lat0: self.lat0,
            lon0: self.lon0,
            dlat: self.dlat,
            dlon: self.dlon,
            ny: self.ny,
            nx: self.nx,
            speed_kt_max: (max_spd * 10.0).round() / 10.0,
            u: u_out,
            v: v_out,
        })
    }

    /// 2nd-order Runge-Kutta (midpoint) forward float trajectory advection (hourly steps, 2h output).
    pub fn advect_float(
        &self,
        start_ts: i64,
        start_lat: f64,
        start_lon: f64,
        alt_m: f64,
        hours: usize,
    ) -> Vec<ForecastPoint> {
        let mut out = Vec::with_capacity(hours / 2 + 1);
        let mut lat = start_lat;
        let mut lon = wrap_lon(start_lon);
        let mut ts = start_ts;
        let dt_s: f64 = 3600.0;
        let deg_per_m_lat = 1.0 / 111_320.0;

        for h in 0..=hours {
            let Some((u1, v1)) = self.sample_uv(ts, lat, lon, alt_m) else {
                break;
            };
            let (spd_ms, heading_to, _) = uv_to_wind(u1, v1);
            if h % 2 == 0 {
                let iso = Utc
                    .timestamp_opt(ts, 0)
                    .single()
                    .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
                    .unwrap_or_default();
                out.push(ForecastPoint {
                    ts,
                    iso,
                    lat: round4(lat),
                    lon: round4(lon),
                    wind_kt: round1(spd_ms * MS_TO_KT),
                    heading_deg: round1(heading_to),
                });
            }
            if h == hours {
                break;
            }
            // Midpoint RK2 step
            let cos_lat1 = lat.to_radians().cos().abs().max(0.15);
            let mid_lat = (lat + 0.5 * v1 * dt_s * deg_per_m_lat).clamp(-82.0, 82.0);
            let mid_lon = wrap_lon(lon + 0.5 * u1 * dt_s * deg_per_m_lat / cos_lat1);
            let mid_ts = ts + 1800;

            let (u2, v2) = self
                .sample_uv(mid_ts, mid_lat, mid_lon, alt_m)
                .unwrap_or((u1, v1));
            let cos_lat2 = mid_lat.to_radians().cos().abs().max(0.15);
            lat = (lat + v2 * dt_s * deg_per_m_lat).clamp(-82.0, 82.0);
            lon = wrap_lon(lon + u2 * dt_s * deg_per_m_lat / cos_lat2);
            ts += 3600;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rk2_zonal_advection() {
        // Uniform 20 m/s eastward wind (u=20, v=0) on tiny 2x4 grid
        let ny = 3;
        let nx = 4;
        let levels = vec![300, 250, 200];
        let times = vec![0, 3600 * 24, 3600 * 48];
        let total = times.len() * levels.len() * ny * nx;
        let cube = GlobalWindCube {
            fetched_utc: "2026-12-22T00:00:00Z".into(),
            model: "test".into(),
            lat0: -40.0,
            lon0: -180.0,
            dlat: 40.0,
            dlon: 90.0,
            ny,
            nx,
            levels_hpa: levels,
            times_ts: times,
            u: vec![20.0; total],
            v: vec![0.0; total],
        };
        let pts = cube.advect_float(0, 0.0, 170.0, 11_000.0, 24);
        assert_eq!(pts.len(), 13);
        // 20 m/s * 86400 s = 1728 km ~= 15.52 deg East -> 170 + 15.52 = -174.48 wrapped!
        let last = pts.last().unwrap();
        assert!((last.lat).abs() < 0.01);
        assert!((last.lon - (-174.48)).abs() < 0.25, "got lon={}", last.lon);
        assert!((last.heading_deg - 90.0).abs() < 0.5);
    }
}
