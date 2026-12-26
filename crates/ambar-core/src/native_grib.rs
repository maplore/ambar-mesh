//! Native 0.25° × 0.25° global upper-air wind engine backed directly by:
//! - ECMWF IFS Open Data (0.25° GRIB2, CC BY 4.0, 6-hourly 00/06/12/18z `oper` cycles)
//! - NOAA GFS Open Data (0.25° GRIB2, Public Domain, 6-hourly 00/06/12/18z cycles)
//!
//! Zero API keys, zero Open-Meteo 429 rate limits, 100% pure-Rust GRIB2 decoding.
//! Stores u, v, temp, AND geopotential height (gh/HGT) across [300, 250, 200, 150, 100] hPa
//! in `AMBGRID2` binary files (~41.5 MB per step) so GPS-altitude crafts interpolate against
//! true local geopotential altitude rather than the 1976 US Standard Atmosphere ISA approximation.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration as ChronoDuration, TimeZone, Timelike, Utc};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracing::{info, warn};

use crate::geo::{isa_pressure_hpa, round1, round4, uv_to_wind, wrap_lon, MS_TO_KT};
use crate::model::{ForecastPoint, JetGrid, WindSample};

pub const NATIVE_LEVELS_HPA: [u16; 5] = [300, 250, 200, 150, 100];
pub const NATIVE_NY: usize = 721; // 90.0 .. -90.0 step -0.25
pub const NATIVE_NX: usize = 1440; // -180.0..179.75 or 0.0..359.75 step +0.25
const NATIVE_CELLS: usize = NATIVE_NY * NATIVE_NX;
const GRID_MAGIC_V2: &[u8; 8] = b"AMBGRID2";
const JET_MAGIC: &[u8; 8] = b"AMBJET25";

#[derive(Debug, Error)]
pub enum NativeGribError {
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("GRIB decode error: {0}")]
    Grib(String),
    #[error("Cycle unavailable: {0}")]
    Unavailable(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeGridHeader {
    pub model: String,
    pub cycle_utc: String,
    pub valid_ts: i64,
    pub valid_utc: String,
    pub grid_spacing_deg: f64,
    pub lat0: f64,
    pub dlat: f64,
    pub lon0: f64,
    pub dlon: f64,
    pub ny: usize,
    pub nx: usize,
    pub levels_hpa: Vec<u16>,
}

/// Decoded single-timestep native 0.25° global upper-air grid (5 pressure levels).
/// Quantized: u_cm & v_cm (0.01 m/s i16), t_c100 (0.01 C i16), gh_m (1 m u16, 0=missing).
#[derive(Debug, Clone)]
pub struct NativeStepGrid {
    pub header: NativeGridHeader,
    pub u_cm: Vec<i16>,
    pub v_cm: Vec<i16>,
    pub t_c100: Vec<i16>,
    pub gh_m: Vec<u16>,
}

/// Compact 4.15 MB native 0.25° 250 hPa slice exported for ambar-mcp get_jet_stream_point.
#[derive(Debug, Clone)]
pub struct NativeJet250Grid {
    pub header: NativeGridHeader,
    pub speed_kt_max: f64,
    pub u_cm: Vec<i16>,
    pub v_cm: Vec<i16>,
}

impl NativeStepGrid {
    pub fn read_header_only(path: &Path) -> Result<NativeGridHeader, NativeGribError> {
        use std::io::Read;
        let mut f = fs::File::open(path)?;
        let mut prefix = [0u8; 12];
        f.read_exact(&mut prefix)?;
        if &prefix[0..8] != GRID_MAGIC_V2 {
            return Err(NativeGribError::Grib("not AMBGRID2".into()));
        }
        let hlen = u32::from_le_bytes(prefix[8..12].try_into().unwrap()) as usize;
        let mut hbuf = vec![0u8; hlen];
        f.read_exact(&mut hbuf)?;
        Ok(serde_json::from_slice(&hbuf)?)
    }

    pub fn save_atomic(&self, path: &Path) -> Result<(), NativeGribError> {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p)?;
        }
        let hdr_bytes = serde_json::to_vec(&self.header)?;
        let n_items = self.u_cm.len();
        let total = 8 + 4 + hdr_bytes.len() + n_items * 8;
        let mut buf = Vec::with_capacity(total);
        buf.extend_from_slice(GRID_MAGIC_V2);
        buf.extend_from_slice(&(hdr_bytes.len() as u32).to_le_bytes());
        buf.extend_from_slice(&hdr_bytes);
        for &val in &self.u_cm {
            buf.extend_from_slice(&val.to_le_bytes());
        }
        for &val in &self.v_cm {
            buf.extend_from_slice(&val.to_le_bytes());
        }
        for &val in &self.t_c100 {
            buf.extend_from_slice(&val.to_le_bytes());
        }
        for &val in &self.gh_m {
            buf.extend_from_slice(&val.to_le_bytes());
        }
        let tmp = path.with_extension("bin.tmp");
        fs::write(&tmp, &buf)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self, NativeGribError> {
        let bytes = fs::read(path)?;
        if bytes.len() < 12 || &bytes[0..8] != GRID_MAGIC_V2 {
            return Err(NativeGribError::Grib("invalid AMBGRID2 magic".into()));
        }
        let hlen = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        if bytes.len() < 12 + hlen {
            return Err(NativeGribError::Grib("truncated AMBGRID2 header".into()));
        }
        let header: NativeGridHeader = serde_json::from_slice(&bytes[12..12 + hlen])?;
        let n_items = header.levels_hpa.len() * header.ny * header.nx;
        let payload = &bytes[12 + hlen..];
        if payload.len() != n_items * 8 {
            return Err(NativeGribError::Grib(format!(
                "AMBGRID2 payload size mismatch: got {}, expected {}",
                payload.len(),
                n_items * 8
            )));
        }
        let read_i16s = |slice: &[u8]| -> Vec<i16> {
            slice
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&c| i16::from_le_bytes(c))
                .collect()
        };
        let read_u16s = |slice: &[u8]| -> Vec<u16> {
            slice
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&c| u16::from_le_bytes(c))
                .collect()
        };
        let b1 = n_items * 2;
        let u_cm = read_i16s(&payload[0..b1]);
        let v_cm = read_i16s(&payload[b1..b1 * 2]);
        let t_c100 = read_i16s(&payload[b1 * 2..b1 * 3]);
        let gh_m = read_u16s(&payload[b1 * 3..b1 * 4]);
        Ok(Self {
            header,
            u_cm,
            v_cm,
            t_c100,
            gh_m,
        })
    }

    fn spatial_weights(&self, lat: f64, lon: f64) -> Option<(usize, usize, usize, f64, f64)> {
        let ny = self.header.ny;
        let nx = self.header.nx;
        if ny < 2 || nx < 2 {
            return None;
        }
        let fy = ((lat - self.header.lat0) / self.header.dlat).clamp(0.0, (ny - 1) as f64);
        let y0 = (fy.floor() as usize).min(ny - 2);
        let wy = fy - y0 as f64;

        let mut fx = (lon - self.header.lon0) / self.header.dlon;
        let span = nx as f64;
        fx = ((fx % span) + span) % span;
        let x0 = (fx.floor() as usize) % nx;
        let x1 = (x0 + 1) % nx;
        let wx = fx - fx.floor();
        Some((y0, x0, x1, wx, wy))
    }

    #[allow(clippy::too_many_arguments)]
    fn bilerp_i16(
        &self,
        arr: &[i16],
        li: usize,
        y0: usize,
        x0: usize,
        x1: usize,
        wx: f64,
        wy: f64,
    ) -> Option<f64> {
        let nx = self.header.nx;
        let base = li * (self.header.ny * nx);
        let v00 = arr[base + y0 * nx + x0];
        let v10 = arr[base + y0 * nx + x1];
        let v01 = arr[base + (y0 + 1) * nx + x0];
        let v11 = arr[base + (y0 + 1) * nx + x1];
        if v00 == i16::MIN || v10 == i16::MIN || v01 == i16::MIN || v11 == i16::MIN {
            return None;
        }
        let a = (1.0 - wx) * (v00 as f64) + wx * (v10 as f64);
        let b = (1.0 - wx) * (v01 as f64) + wx * (v11 as f64);
        Some(((1.0 - wy) * a + wy * b) * 0.01)
    }

    fn bilerp_gh(
        &self,
        li: usize,
        y0: usize,
        x0: usize,
        x1: usize,
        wx: f64,
        wy: f64,
    ) -> Option<f64> {
        let nx = self.header.nx;
        let base = li * (self.header.ny * nx);
        let v00 = self.gh_m[base + y0 * nx + x0];
        let v10 = self.gh_m[base + y0 * nx + x1];
        let v01 = self.gh_m[base + (y0 + 1) * nx + x0];
        let v11 = self.gh_m[base + (y0 + 1) * nx + x1];
        if v00 == 0 || v10 == 0 || v01 == 0 || v11 == 0 {
            return None;
        }
        let a = (1.0 - wx) * (v00 as f64) + wx * (v10 as f64);
        let b = (1.0 - wx) * (v01 as f64) + wx * (v11 as f64);
        Some((1.0 - wy) * a + wy * b)
    }

    /// Bilinear spatial + vertical interpolation at exact `(lat, lon)`.
    /// Uses `measured_pressure_hpa` directly in log-pressure when available; otherwise
    /// interpolates vertically against the model's TRUE local geopotential heights `gh_m`
    /// (falling back to ISA only if `gh_m` is missing), returning `(u, v, temp_c, eff_p_hpa)`.
    pub fn sample_uv_temp_alt(
        &self,
        lat: f64,
        lon: f64,
        alt_m: f64,
        measured_pressure_hpa: Option<f64>,
    ) -> Option<(f64, f64, Option<f64>, f64)> {
        let nl = self.header.levels_hpa.len();
        if nl == 0 {
            return None;
        }
        let (y0, x0, x1, wx, wy) = self.spatial_weights(lat, lon)?;

        let (l0, l1, wl, eff_p) =
            if let Some(p) = measured_pressure_hpa.filter(|x| (50.0..=500.0).contains(x)) {
                let (a, b, w) = log_p_bracket(&self.header.levels_hpa, p);
                (a, b, w, p)
            } else {
                // Compute local model geopotential heights across levels [300, 250, 200, 150, 100]
                let mut ghs: Vec<f64> = Vec::with_capacity(nl);
                let mut all_gh = true;
                for li in 0..nl {
                    if let Some(z) = self.bilerp_gh(li, y0, x0, x1, wx, wy) {
                        ghs.push(z);
                    } else {
                        all_gh = false;
                        break;
                    }
                }
                if all_gh && ghs.len() == nl {
                    let (a, b, w) = height_bracket(&ghs, alt_m);
                    let p_hi = (self.header.levels_hpa[a] as f64).ln();
                    let p_lo = (self.header.levels_hpa[b] as f64).ln();
                    let eff_p = (p_hi * (1.0 - w) + p_lo * w).exp();
                    (a, b, w, eff_p)
                } else {
                    let p = isa_pressure_hpa(alt_m);
                    let (a, b, w) = log_p_bracket(&self.header.levels_hpa, p);
                    (a, b, w, p)
                }
            };

        let u0 = self.bilerp_i16(&self.u_cm, l0, y0, x0, x1, wx, wy)?;
        let v0 = self.bilerp_i16(&self.v_cm, l0, y0, x0, x1, wx, wy)?;
        let (u, v) = if l0 == l1 {
            (u0, v0)
        } else {
            let u1 = self.bilerp_i16(&self.u_cm, l1, y0, x0, x1, wx, wy)?;
            let v1 = self.bilerp_i16(&self.v_cm, l1, y0, x0, x1, wx, wy)?;
            (u0 * (1.0 - wl) + u1 * wl, v0 * (1.0 - wl) + v1 * wl)
        };

        let t0 = self.bilerp_i16(&self.t_c100, l0, y0, x0, x1, wx, wy);
        let temp_c = if l0 == l1 {
            t0
        } else {
            match (t0, self.bilerp_i16(&self.t_c100, l1, y0, x0, x1, wx, wy)) {
                (Some(a), Some(b)) => Some(a * (1.0 - wl) + b * wl),
                (a, b) => a.or(b),
            }
        };

        Some((u, v, temp_c, eff_p))
    }

    pub fn sample_geopotential_m(&self, lat: f64, lon: f64, pressure_hpa: u16) -> Option<f64> {
        let li = self
            .header
            .levels_hpa
            .iter()
            .position(|&p| p == pressure_hpa)?;
        let (y0, x0, x1, wx, wy) = self.spatial_weights(lat, lon)?;
        self.bilerp_gh(li, y0, x0, x1, wx, wy)
    }

    pub fn sample_uv_temp(
        &self,
        lat: f64,
        lon: f64,
        pressure_hpa: f64,
    ) -> Option<(f64, f64, Option<f64>)> {
        let (u, v, t, _) = self.sample_uv_temp_alt(lat, lon, 10_400.0, Some(pressure_hpa))?;
        Some((u, v, t))
    }

    pub fn export_native_jet_250(&self) -> Option<NativeJet250Grid> {
        let l_idx = self.header.levels_hpa.iter().position(|&p| p == 250)?;
        let cells = self.header.ny * self.header.nx;
        let base = l_idx * cells;
        let u_cm = self.u_cm[base..base + cells].to_vec();
        let v_cm = self.v_cm[base..base + cells].to_vec();
        let mut max_spd = 0.0f64;
        for i in 0..cells {
            if u_cm[i] == i16::MIN || v_cm[i] == i16::MIN {
                continue;
            }
            let spd = ((u_cm[i] as f64) * 0.01).hypot((v_cm[i] as f64) * 0.01) * MS_TO_KT;
            if spd > max_spd {
                max_spd = spd;
            }
        }
        let mut hdr = self.header.clone();
        hdr.levels_hpa = vec![250];
        Some(NativeJet250Grid {
            header: hdr,
            speed_kt_max: round1(max_spd),
            u_cm,
            v_cm,
        })
    }

    /// Downsampled 12° visual grid (`jet_250.json`) strictly for globe particle animation.
    pub fn export_visual_jet_grid(&self, level_hpa: u16) -> Option<JetGrid> {
        let lat0 = -72.0;
        let lon0 = -180.0;
        let dlat = 12.0;
        let dlon = 12.0;
        let ny = 13usize;
        let nx = 30usize;
        let mut u_out = Vec::with_capacity(ny * nx);
        let mut v_out = Vec::with_capacity(ny * nx);
        let mut max_spd = 0.0f64;
        for iy in 0..ny {
            let lat = lat0 + iy as f64 * dlat;
            for ix in 0..nx {
                let lon = lon0 + ix as f64 * dlon;
                let (u, v, _) = self.sample_uv_temp(lat, lon, f64::from(level_hpa))?;
                let spd = u.hypot(v) * MS_TO_KT;
                if spd > max_spd {
                    max_spd = spd;
                }
                u_out.push(((u * 10.0).round() / 10.0) as f32);
                v_out.push(((v * 10.0).round() / 10.0) as f32);
            }
        }
        Some(JetGrid {
            generated_utc: Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            valid_utc: self.header.valid_utc.clone(),
            cycle_utc: Some(self.header.cycle_utc.clone()),
            model: self.header.model.clone(),
            source: Some("ecmwf_open_data_0p25_downsampled_12deg".to_string()),
            grid_spacing_deg: Some(12.0),
            purpose: Some(
                "12° visual grid (globe animation only; scoring & MCP use native 0.25°)"
                    .to_string(),
            ),
            level_hpa,
            lat0,
            lon0,
            dlat,
            dlon,
            ny,
            nx,
            speed_kt_max: round1(max_spd) as f32,
            u: u_out,
            v: v_out,
        })
    }
}

impl NativeJet250Grid {
    pub fn save_atomic(&self, path: &Path) -> Result<(), NativeGribError> {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p)?;
        }
        let hdr_bytes = serde_json::to_vec(&self.header)?;
        let n = self.u_cm.len();
        let mut buf = Vec::with_capacity(8 + 8 + 4 + hdr_bytes.len() + n * 4);
        buf.extend_from_slice(JET_MAGIC);
        buf.extend_from_slice(&self.speed_kt_max.to_le_bytes());
        buf.extend_from_slice(&(hdr_bytes.len() as u32).to_le_bytes());
        buf.extend_from_slice(&hdr_bytes);
        for &val in &self.u_cm {
            buf.extend_from_slice(&val.to_le_bytes());
        }
        for &val in &self.v_cm {
            buf.extend_from_slice(&val.to_le_bytes());
        }
        let tmp = path.with_extension("bin.tmp");
        fs::write(&tmp, &buf)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self, NativeGribError> {
        let bytes = fs::read(path)?;
        if bytes.len() < 20 || &bytes[0..8] != JET_MAGIC {
            return Err(NativeGribError::Grib("invalid AMBJET25 magic".into()));
        }
        let speed_kt_max = f64::from_le_bytes(bytes[8..16].try_into().unwrap());
        let hlen = u32::from_le_bytes(bytes[16..20].try_into().unwrap()) as usize;
        if bytes.len() < 20 + hlen {
            return Err(NativeGribError::Grib("truncated AMBJET25 header".into()));
        }
        let header: NativeGridHeader = serde_json::from_slice(&bytes[20..20 + hlen])?;
        let n = header.ny * header.nx;
        let payload = &bytes[20 + hlen..];
        if payload.len() != n * 4 {
            return Err(NativeGribError::Grib(
                "AMBJET25 payload size mismatch".into(),
            ));
        }
        let u_cm: Vec<i16> = payload[0..n * 2]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| i16::from_le_bytes(c))
            .collect();
        let v_cm: Vec<i16> = payload[n * 2..n * 4]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| i16::from_le_bytes(c))
            .collect();
        Ok(Self {
            header,
            speed_kt_max,
            u_cm,
            v_cm,
        })
    }

    pub fn sample_uv(&self, lat: f64, lon: f64) -> Option<(f64, f64)> {
        let ny = self.header.ny;
        let nx = self.header.nx;
        if ny < 2 || nx < 2 {
            return None;
        }
        let fy = ((lat - self.header.lat0) / self.header.dlat).clamp(0.0, (ny - 1) as f64);
        let y0 = (fy.floor() as usize).min(ny - 2);
        let wy = fy - y0 as f64;

        let mut fx = (lon - self.header.lon0) / self.header.dlon;
        let span = nx as f64;
        fx = ((fx % span) + span) % span;
        let x0 = (fx.floor() as usize) % nx;
        let x1 = (x0 + 1) % nx;
        let wx = fx - fx.floor();

        let bilerp = |arr: &[i16]| -> Option<f64> {
            let v00 = arr[y0 * nx + x0];
            let v10 = arr[y0 * nx + x1];
            let v01 = arr[(y0 + 1) * nx + x0];
            let v11 = arr[(y0 + 1) * nx + x1];
            if v00 == i16::MIN || v10 == i16::MIN || v01 == i16::MIN || v11 == i16::MIN {
                return None;
            }
            let a = (1.0 - wx) * (v00 as f64) + wx * (v10 as f64);
            let b = (1.0 - wx) * (v01 as f64) + wx * (v11 as f64);
            Some(((1.0 - wy) * a + wy * b) * 0.01)
        };
        Some((bilerp(&self.u_cm)?, bilerp(&self.v_cm)?))
    }
}

fn log_p_bracket(levels: &[u16], p: f64) -> (usize, usize, f64) {
    if levels.is_empty() {
        return (0, 0, 0.0);
    }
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

/// Bracket GPS altitude `alt_m` against ascending local geopotential heights `[z_300, z_250, ..., z_100]`.
fn height_bracket(ghs: &[f64], alt_m: f64) -> (usize, usize, f64) {
    if ghs.is_empty() {
        return (0, 0, 0.0);
    }
    if alt_m <= ghs[0] {
        return (0, 0, 0.0);
    }
    let last = ghs.len() - 1;
    if alt_m >= ghs[last] {
        return (last, last, 0.0);
    }
    for i in 0..last {
        let z0 = ghs[i];
        let z1 = ghs[i + 1];
        if alt_m >= z0 && alt_m <= z1 && z1 > z0 {
            let w = ((alt_m - z0) / (z1 - z0)).clamp(0.0, 1.0);
            return (i, i + 1, w);
        }
    }
    (last, last, 0.0)
}

fn decode_single_grib2(raw: &[u8]) -> Result<(Vec<f32>, usize, usize, f64, f64), NativeGribError> {
    let (mut ni, mut nj, mut lat1, mut lon1) = (NATIVE_NX, NATIVE_NY, 90.0f64, 0.0f64);
    let mut pos = 16usize;
    while pos + 5 < raw.len() {
        if &raw[pos..pos + 4] == b"7777" {
            break;
        }
        let slen = u32::from_be_bytes(raw[pos..pos + 4].try_into().unwrap()) as usize;
        if slen < 5 || pos + slen > raw.len() {
            break;
        }
        let snum = raw[pos + 4];
        if snum == 3 && slen >= 55 {
            ni = u32::from_be_bytes(raw[pos + 30..pos + 34].try_into().unwrap()) as usize;
            nj = u32::from_be_bytes(raw[pos + 34..pos + 38].try_into().unwrap()) as usize;
            let raw_lat1 = u32::from_be_bytes(raw[pos + 46..pos + 50].try_into().unwrap());
            let raw_lon1 = u32::from_be_bytes(raw[pos + 50..pos + 54].try_into().unwrap());
            let decode_grib_signed = |v: u32| -> f64 {
                let mag = (v & 0x7fff_ffff) as f64 / 1_000_000.0;
                if (v & 0x8000_0000) != 0 {
                    -mag
                } else {
                    mag
                }
            };
            lat1 = decode_grib_signed(raw_lat1);
            lon1 = decode_grib_signed(raw_lon1);
            if (lon1 - 180.0).abs() < 0.01 {
                lon1 = -180.0;
            }
        }
        pos += slen;
    }

    let grib2 = grib::from_reader(Cursor::new(raw))
        .map_err(|e| NativeGribError::Grib(format!("grib parse: {e}")))?;
    let (_, submsg) = grib2
        .iter()
        .next()
        .ok_or_else(|| NativeGribError::Grib("empty GRIB2 message".into()))?;
    let decoder = grib::Grib2SubmessageDecoder::from(submsg)
        .map_err(|e| NativeGribError::Grib(format!("decoder init: {e}")))?;
    let values: Vec<f32> = decoder
        .dispatch()
        .map_err(|e| NativeGribError::Grib(format!("decoder dispatch: {e}")))?
        .collect();
    if values.len() != ni * nj {
        return Err(NativeGribError::Grib(format!(
            "decoded {} values, expected {}x{}={}",
            values.len(),
            ni,
            nj,
            ni * nj
        )));
    }
    Ok((values, ni, nj, lat1, lon1))
}

fn quantize_cm(v: f32) -> i16 {
    if !v.is_finite() {
        return i16::MIN;
    }
    (v * 100.0).round().clamp(-32700.0, 32700.0) as i16
}

fn quantize_temp_c(kelvin: f32) -> i16 {
    if !kelvin.is_finite() {
        return i16::MIN;
    }
    let c = kelvin - 273.15;
    (c * 100.0).round().clamp(-32700.0, 32700.0) as i16
}

fn quantize_gh_m(meters: f32) -> u16 {
    if !meters.is_finite() || meters <= 0.0 {
        return 0;
    }
    meters.round().clamp(1.0, 65_000.0) as u16
}

async fn fetch_byte_range(
    client: &Client,
    url: &str,
    start: u64,
    end: u64,
) -> Result<Vec<u8>, NativeGribError> {
    for attempt in 0..3u64 {
        let resp = client
            .get(url)
            .header("Range", format!("bytes={}-{}", start, end))
            .send()
            .await?;
        if (resp.status().as_u16() == 503 || resp.status().as_u16() == 429) && attempt < 2 {
            tokio::time::sleep(std::time::Duration::from_millis(400 * (attempt + 1))).await;
            continue;
        }
        let resp = resp.error_for_status()?;
        return Ok(resp.bytes().await?.to_vec());
    }
    unreachable!()
}

/// Discover latest published 6-hourly ECMWF IFS 0.25° `oper` cycle (00z/06z/12z/18z).
pub async fn find_latest_ecmwf_cycle(
    client: &Client,
    now_ts: i64,
) -> Option<(String, DateTime<Utc>, String)> {
    let now = DateTime::from_timestamp(now_ts, 0).unwrap_or_else(Utc::now);
    let base_hour = (now.hour() / 6) * 6;
    let base = now.date_naive().and_hms_opt(base_hour, 0, 0)?.and_utc();

    let hosts = [
        "https://data.ecmwf.int/forecasts",
        "https://ecmwf-forecasts.s3.eu-central-1.amazonaws.com",
    ];
    for shift_h in [0i64, 6, 12, 18, 24, 30] {
        let cyc = base - ChronoDuration::hours(shift_h);
        let d = cyc.format("%Y%m%d").to_string();
        let h = cyc.format("%H").to_string();
        for host in hosts {
            let idx = format!("{host}/{d}/{h}z/ifs/0p25/oper/{d}{h}0000-0h-oper-fc.index");
            if let Ok(resp) = client.head(&idx).send().await {
                if resp.status().is_success() {
                    return Some((host.to_string(), cyc, "oper".to_string()));
                }
            }
        }
    }
    None
}

pub async fn fetch_ecmwf_step(
    client: &Client,
    host: &str,
    cycle: DateTime<Utc>,
    stream: &str,
    step_h: u32,
) -> Result<NativeStepGrid, NativeGribError> {
    let d = cycle.format("%Y%m%d").to_string();
    let h = cycle.format("%H").to_string();
    let idx_url =
        format!("{host}/{d}/{h}z/ifs/0p25/{stream}/{d}{h}0000-{step_h}h-{stream}-fc.index");
    let grib_url = idx_url.replace(".index", ".grib2");
    let idx_text = client
        .get(&idx_url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;

    #[derive(Deserialize)]
    struct EcmwfIdx {
        param: String,
        #[serde(default)]
        levelist: Option<serde_json::Value>,
        #[serde(rename = "_offset")]
        offset: u64,
        #[serde(rename = "_length")]
        length: u64,
    }

    let mut targets: Vec<(String, u16, u64, u64)> = Vec::new();
    for line in idx_text.lines() {
        let Ok(row) = serde_json::from_str::<EcmwfIdx>(line) else {
            continue;
        };
        if !matches!(row.param.as_str(), "u" | "v" | "t" | "gh") {
            continue;
        }
        let lvl_opt = match row.levelist {
            Some(serde_json::Value::String(s)) => s.parse::<u16>().ok(),
            Some(serde_json::Value::Number(n)) => n.as_u64().map(|x| x as u16),
            _ => None,
        };
        if let Some(lvl) = lvl_opt {
            if NATIVE_LEVELS_HPA.contains(&lvl) {
                targets.push((row.param, lvl, row.offset, row.length));
            }
        }
    }

    if targets.len() < 15 {
        return Err(NativeGribError::Grib(format!(
            "ECMWF index {} only matched {} upper-air fields",
            idx_url,
            targets.len()
        )));
    }

    let mut u_cm = vec![i16::MIN; NATIVE_LEVELS_HPA.len() * NATIVE_CELLS];
    let mut v_cm = vec![i16::MIN; NATIVE_LEVELS_HPA.len() * NATIVE_CELLS];
    let mut t_c100 = vec![i16::MIN; NATIVE_LEVELS_HPA.len() * NATIVE_CELLS];
    let mut gh_m = vec![0u16; NATIVE_LEVELS_HPA.len() * NATIVE_CELLS];
    let mut lat0 = 90.0;
    let mut lon0 = -180.0;

    for chunk in targets.chunks(5) {
        let mut handles = Vec::with_capacity(chunk.len());
        for (param, lvl, off, len) in chunk {
            let c = client.clone();
            let u = grib_url.clone();
            let p_owned = param.clone();
            let l_owned = *lvl;
            let start = *off;
            let end = *off + *len - 1;
            handles.push(tokio::spawn(async move {
                let raw = fetch_byte_range(&c, &u, start, end).await?;
                Ok::<_, NativeGribError>((p_owned, l_owned, raw))
            }));
        }
        for hdl in handles {
            let (param, lvl, raw) = hdl
                .await
                .map_err(|e| NativeGribError::Grib(format!("join err: {e}")))??;
            let Some(li) = NATIVE_LEVELS_HPA.iter().position(|&p| p == lvl) else {
                continue;
            };
            let (vals, ni, nj, g_lat1, g_lon1) = decode_single_grib2(&raw)?;
            if ni != NATIVE_NX || nj != NATIVE_NY {
                return Err(NativeGribError::Grib(format!(
                    "unexpected ECMWF dimensions {}x{}",
                    ni, nj
                )));
            }
            lat0 = g_lat1;
            lon0 = g_lon1;
            let base = li * NATIVE_CELLS;
            match param.as_str() {
                "u" => {
                    for (i, &val) in vals.iter().enumerate() {
                        u_cm[base + i] = quantize_cm(val);
                    }
                }
                "v" => {
                    for (i, &val) in vals.iter().enumerate() {
                        v_cm[base + i] = quantize_cm(val);
                    }
                }
                "t" => {
                    for (i, &val) in vals.iter().enumerate() {
                        t_c100[base + i] = quantize_temp_c(val);
                    }
                }
                "gh" => {
                    for (i, &val) in vals.iter().enumerate() {
                        gh_m[base + i] = quantize_gh_m(val);
                    }
                }
                _ => {}
            }
        }
    }

    let valid_dt = cycle + ChronoDuration::hours(i64::from(step_h));
    Ok(NativeStepGrid {
        header: NativeGridHeader {
            model: "ecmwf_ifs_0p25_grib2".to_string(),
            cycle_utc: cycle.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            valid_ts: valid_dt.timestamp(),
            valid_utc: valid_dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            grid_spacing_deg: 0.25,
            lat0,
            dlat: -0.25,
            lon0,
            dlon: 0.25,
            ny: NATIVE_NY,
            nx: NATIVE_NX,
            levels_hpa: NATIVE_LEVELS_HPA.to_vec(),
        },
        u_cm,
        v_cm,
        t_c100,
        gh_m,
    })
}

pub async fn find_latest_gfs_cycle(
    client: &Client,
    now_ts: i64,
) -> Option<(String, DateTime<Utc>)> {
    let now = DateTime::from_timestamp(now_ts, 0).unwrap_or_else(Utc::now);
    let base_hour = (now.hour() / 6) * 6;
    let base = now.date_naive().and_hms_opt(base_hour, 0, 0)?.and_utc();

    let hosts = [
        "https://noaa-gfs-bdp-pds.s3.amazonaws.com",
        "https://nomads.ncep.noaa.gov/pub/data/nccf/com/gfs/prod",
    ];
    for shift_h in [0i64, 6, 12, 18, 24] {
        let cyc = base - ChronoDuration::hours(shift_h);
        let d = cyc.format("%Y%m%d").to_string();
        let h = cyc.format("%H").to_string();
        for host in hosts {
            let idx = format!("{host}/gfs.{d}/{h}/atmos/gfs.t{h}z.pgrb2.0p25.f006.idx");
            if let Ok(resp) = client.head(&idx).send().await {
                if resp.status().is_success() {
                    return Some((host.to_string(), cyc));
                }
            }
        }
    }
    None
}

pub async fn fetch_gfs_step(
    client: &Client,
    host: &str,
    cycle: DateTime<Utc>,
    step_h: u32,
) -> Result<NativeStepGrid, NativeGribError> {
    let d = cycle.format("%Y%m%d").to_string();
    let h = cycle.format("%H").to_string();
    let grib_url = format!("{host}/gfs.{d}/{h}/atmos/gfs.t{h}z.pgrb2.0p25.f{step_h:03}");
    let idx_url = format!("{grib_url}.idx");
    let idx_text = client
        .get(&idx_url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;

    let rows: Vec<Vec<&str>> = idx_text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split(':').collect())
        .collect();

    let mut targets: Vec<(String, u16, u64, u64)> = Vec::new();
    for (i, cols) in rows.iter().enumerate() {
        if cols.len() < 5 {
            continue;
        }
        let var = cols[3];
        let lev = cols[4];
        if !matches!(var, "UGRD" | "VGRD" | "TMP" | "HGT") {
            continue;
        }
        let Some(lvl_str) = lev.strip_suffix(" mb") else {
            continue;
        };
        let Ok(lvl) = lvl_str.parse::<u16>() else {
            continue;
        };
        if !NATIVE_LEVELS_HPA.contains(&lvl) {
            continue;
        }
        let Ok(start) = cols[1].parse::<u64>() else {
            continue;
        };
        let end = rows
            .get(i + 1)
            .and_then(|n| n.get(1))
            .and_then(|s| s.parse::<u64>().ok())
            .map(|n| n.saturating_sub(1))
            .unwrap_or(start + 2_000_000);
        targets.push((var.to_string(), lvl, start, end));
    }

    if targets.len() < 15 {
        return Err(NativeGribError::Grib(format!(
            "GFS index {} only matched {} upper-air fields",
            idx_url,
            targets.len()
        )));
    }

    let mut u_cm = vec![i16::MIN; NATIVE_LEVELS_HPA.len() * NATIVE_CELLS];
    let mut v_cm = vec![i16::MIN; NATIVE_LEVELS_HPA.len() * NATIVE_CELLS];
    let mut t_c100 = vec![i16::MIN; NATIVE_LEVELS_HPA.len() * NATIVE_CELLS];
    let mut gh_m = vec![0u16; NATIVE_LEVELS_HPA.len() * NATIVE_CELLS];
    let mut lat0 = 90.0;
    let mut lon0 = 0.0;

    for chunk in targets.chunks(5) {
        let mut handles = Vec::with_capacity(chunk.len());
        for (var, lvl, start, end) in chunk {
            let c = client.clone();
            let u = grib_url.clone();
            let v_owned = var.clone();
            let l_owned = *lvl;
            let s0 = *start;
            let e0 = *end;
            handles.push(tokio::spawn(async move {
                let raw = fetch_byte_range(&c, &u, s0, e0).await?;
                Ok::<_, NativeGribError>((v_owned, l_owned, raw))
            }));
        }
        for hdl in handles {
            let (var, lvl, raw) = hdl
                .await
                .map_err(|e| NativeGribError::Grib(format!("join err: {e}")))??;
            let Some(li) = NATIVE_LEVELS_HPA.iter().position(|&p| p == lvl) else {
                continue;
            };
            let (vals, ni, nj, g_lat1, g_lon1) = decode_single_grib2(&raw)?;
            if ni != NATIVE_NX || nj != NATIVE_NY {
                return Err(NativeGribError::Grib(format!(
                    "unexpected GFS dimensions {}x{}",
                    ni, nj
                )));
            }
            lat0 = g_lat1;
            lon0 = g_lon1;
            let base = li * NATIVE_CELLS;
            match var.as_str() {
                "UGRD" => {
                    for (i, &val) in vals.iter().enumerate() {
                        u_cm[base + i] = quantize_cm(val);
                    }
                }
                "VGRD" => {
                    for (i, &val) in vals.iter().enumerate() {
                        v_cm[base + i] = quantize_cm(val);
                    }
                }
                "TMP" => {
                    for (i, &val) in vals.iter().enumerate() {
                        t_c100[base + i] = quantize_temp_c(val);
                    }
                }
                "HGT" => {
                    for (i, &val) in vals.iter().enumerate() {
                        gh_m[base + i] = quantize_gh_m(val);
                    }
                }
                _ => {}
            }
        }
    }

    let valid_dt = cycle + ChronoDuration::hours(i64::from(step_h));
    Ok(NativeStepGrid {
        header: NativeGridHeader {
            model: "noaa_gfs_0p25_grib2".to_string(),
            cycle_utc: cycle.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            valid_ts: valid_dt.timestamp(),
            valid_utc: valid_dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            grid_spacing_deg: 0.25,
            lat0,
            dlat: -0.25,
            lon0,
            dlon: 0.25,
            ny: NATIVE_NY,
            nx: NATIVE_NX,
            levels_hpa: NATIVE_LEVELS_HPA.to_vec(),
        },
        u_cm,
        v_cm,
        t_c100,
        gh_m,
    })
}

pub struct NativeWindStore {
    pub model_key: String,
    pub dir: PathBuf,
    pub steps: BTreeMap<i64, PathBuf>,
    step_cycles: HashMap<i64, i64>,
    loaded: HashMap<i64, NativeStepGrid>,
    lru: Vec<i64>,
}

impl NativeWindStore {
    pub fn open(cache_dir: &Path, model_key: &str) -> Self {
        let dir = cache_dir.join("native_grids").join(model_key);
        let _ = fs::create_dir_all(&dir);
        let mut steps = BTreeMap::new();
        let mut step_cycles = HashMap::new();
        if let Ok(entries) = fs::read_dir(&dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.extension().and_then(|s| s.to_str()) == Some("bin") {
                    if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                        if let Ok(ts) = stem.parse::<i64>() {
                            if let Ok(hdr) = NativeStepGrid::read_header_only(&p) {
                                let cyc_ts = DateTime::parse_from_rfc3339(&hdr.cycle_utc)
                                    .map(|d| d.timestamp())
                                    .unwrap_or(0);
                                steps.insert(ts, p);
                                step_cycles.insert(ts, cyc_ts);
                            } else {
                                // Remove legacy AMBGRID1 files transparently
                                let _ = fs::remove_file(&p);
                            }
                        }
                    }
                }
            }
        }
        Self {
            model_key: model_key.to_string(),
            dir,
            steps,
            step_cycles,
            loaded: HashMap::new(),
            lru: Vec::new(),
        }
    }

    pub fn clear_ram(&mut self) {
        self.loaded.clear();
        self.lru.clear();
    }

    pub fn prune(&mut self, now_ts: i64) {
        let min_ts = now_ts - 36 * 3600;
        let max_ts = now_ts + 72 * 3600;
        let stale: Vec<i64> = self
            .steps
            .keys()
            .copied()
            .filter(|&ts| ts < min_ts || ts > max_ts)
            .collect();
        for ts in stale {
            if let Some(p) = self.steps.remove(&ts) {
                let _ = fs::remove_file(p);
            }
            self.step_cycles.remove(&ts);
            self.loaded.remove(&ts);
            self.lru.retain(|&x| x != ts);
        }
    }

    fn get_step(&mut self, ts: i64) -> Option<&NativeStepGrid> {
        if !self.loaded.contains_key(&ts) {
            let path = self.steps.get(&ts)?.clone();
            let grid = NativeStepGrid::load(&path).ok()?;
            // Keep up to 11 steps (~450 MB max while active, cleared after each model pass)
            while self.lru.len() >= 11 {
                let evict = self.lru.remove(0);
                self.loaded.remove(&evict);
            }
            self.loaded.insert(ts, grid);
            self.lru.push(ts);
        }
        self.loaded.get(&ts)
    }

    pub async fn sync_recent_steps(
        &mut self,
        client: &Client,
        now_ts: i64,
        include_48h_forecast: bool,
    ) -> Result<(usize, Option<String>), NativeGribError> {
        let mut target_valid: Vec<i64> = Vec::new();
        let snap3 = (now_ts / 10800) * 10800;
        for h in (-24..=3).step_by(3) {
            target_valid.push(snap3 + h * 3600);
        }
        if include_48h_forecast {
            for h in (6..=48).step_by(6) {
                target_valid.push(snap3 + h * 3600);
            }
        }

        let mut fetched = 0usize;
        if self.model_key == "ecmwf" {
            let Some((host, latest_cyc, stream)) = find_latest_ecmwf_cycle(client, now_ts).await
            else {
                return Err(NativeGribError::Unavailable(
                    "No ECMWF Open Data cycle found".into(),
                ));
            };
            let cyc_iso = latest_cyc.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            // 6-hourly cycles: 00z, 06z, 12z, 18z (all `oper`)
            let candidates: Vec<DateTime<Utc>> = (0..=6)
                .map(|k| latest_cyc - ChronoDuration::hours(k * 6))
                .collect();

            for vts in target_valid {
                let mut picked = None;
                for &c in &candidates {
                    let diff_h = (vts - c.timestamp()) / 3600;
                    if (0..=90).contains(&diff_h) && diff_h % 3 == 0 {
                        picked = Some((c, diff_h as u32));
                        break;
                    }
                }
                let Some((cyc, step_h)) = picked else {
                    continue;
                };
                // Skip if we already cached this exact valid_ts from an equally fresh or newer cycle!
                if let Some(&existing_cyc) = self.step_cycles.get(&vts) {
                    if existing_cyc >= cyc.timestamp() {
                        continue;
                    }
                }
                match fetch_ecmwf_step(client, &host, cyc, &stream, step_h).await {
                    Ok(grid) => {
                        let path = self.dir.join(format!("{}.bin", vts));
                        grid.save_atomic(&path)?;
                        self.steps.insert(vts, path);
                        self.step_cycles.insert(vts, cyc.timestamp());
                        self.loaded.remove(&vts);
                        fetched += 1;
                        info!(
                            model = "ecmwf_0p25",
                            valid_utc = %grid.header.valid_utc,
                            cycle = %grid.header.cycle_utc,
                            step_h = step_h,
                            "cached native 0.25° ECMWF grid (u/v/t/gh)"
                        );
                    }
                    Err(e) => {
                        warn!(err = %e, valid_ts = vts, step_h = step_h, "failed to fetch ECMWF 0.25° step");
                    }
                }
            }
            Ok((fetched, Some(cyc_iso)))
        } else {
            let Some((host, latest_cyc)) = find_latest_gfs_cycle(client, now_ts).await else {
                return Err(NativeGribError::Unavailable(
                    "No NOAA GFS cycle found".into(),
                ));
            };
            let cyc_iso = latest_cyc.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            let cycles: Vec<DateTime<Utc>> = (0..=6)
                .map(|k| latest_cyc - ChronoDuration::hours(k * 6))
                .collect();

            for vts in target_valid {
                let mut picked = None;
                for &c in &cycles {
                    let diff_h = (vts - c.timestamp()) / 3600;
                    if (0..=120).contains(&diff_h) {
                        picked = Some((c, diff_h as u32));
                        break;
                    }
                }
                let Some((cyc, step_h)) = picked else {
                    continue;
                };
                if let Some(&existing_cyc) = self.step_cycles.get(&vts) {
                    if existing_cyc >= cyc.timestamp() {
                        continue;
                    }
                }
                match fetch_gfs_step(client, &host, cyc, step_h).await {
                    Ok(grid) => {
                        let path = self.dir.join(format!("{}.bin", vts));
                        grid.save_atomic(&path)?;
                        self.steps.insert(vts, path);
                        self.step_cycles.insert(vts, cyc.timestamp());
                        self.loaded.remove(&vts);
                        fetched += 1;
                        info!(
                            model = "gfs_0p25",
                            valid_utc = %grid.header.valid_utc,
                            cycle = %grid.header.cycle_utc,
                            step_h = step_h,
                            "cached native 0.25° GFS grid (u/v/t/HGT)"
                        );
                    }
                    Err(e) => {
                        warn!(err = %e, valid_ts = vts, step_h = step_h, "failed to fetch GFS 0.25° step");
                    }
                }
            }
            Ok((fetched, Some(cyc_iso)))
        }
    }

    pub fn sample_uv_meta(
        &mut self,
        ts: i64,
        lat: f64,
        lon: f64,
        alt_m: f64,
        measured_pressure_hpa: Option<f64>,
    ) -> Option<(f64, f64, Option<f64>, f64, String, String)> {
        if self.steps.is_empty() {
            return None;
        }
        let prev = self.steps.range(..=ts).next_back().map(|(&k, _)| k);
        let next = self.steps.range(ts..).next().map(|(&k, _)| k);
        match (prev, next) {
            (Some(t0), Some(t1)) if t0 == t1 => {
                let g = self.get_step(t0)?;
                let (u, v, temp, eff_p) =
                    g.sample_uv_temp_alt(lat, lon, alt_m, measured_pressure_hpa)?;
                Some((
                    u,
                    v,
                    temp,
                    eff_p,
                    g.header.model.clone(),
                    g.header.cycle_utc.clone(),
                ))
            }
            (Some(t0), Some(t1)) if (t1 - t0) <= 6 * 3600 => {
                let wt = ((ts - t0) as f64 / (t1 - t0) as f64).clamp(0.0, 1.0);
                let (u0, v0, temp0, p0, model, cyc) = {
                    let g0 = self.get_step(t0)?;
                    let (u, v, t, p) =
                        g0.sample_uv_temp_alt(lat, lon, alt_m, measured_pressure_hpa)?;
                    (
                        u,
                        v,
                        t,
                        p,
                        g0.header.model.clone(),
                        g0.header.cycle_utc.clone(),
                    )
                };
                let (u1, v1, temp1, p1) = {
                    let g1 = self.get_step(t1)?;
                    g1.sample_uv_temp_alt(lat, lon, alt_m, measured_pressure_hpa)?
                };
                let u = u0 * (1.0 - wt) + u1 * wt;
                let v = v0 * (1.0 - wt) + v1 * wt;
                let p = p0 * (1.0 - wt) + p1 * wt;
                let temp = match (temp0, temp1) {
                    (Some(a), Some(b)) => Some(a * (1.0 - wt) + b * wt),
                    (a, b) => a.or(b),
                };
                Some((u, v, temp, p, model, cyc))
            }
            (Some(t0), _) if (ts - t0).abs() <= 3 * 3600 => {
                let g = self.get_step(t0)?;
                let (u, v, temp, eff_p) =
                    g.sample_uv_temp_alt(lat, lon, alt_m, measured_pressure_hpa)?;
                Some((
                    u,
                    v,
                    temp,
                    eff_p,
                    g.header.model.clone(),
                    g.header.cycle_utc.clone(),
                ))
            }
            (_, Some(t1)) if (t1 - ts).abs() <= 3 * 3600 => {
                let g = self.get_step(t1)?;
                let (u, v, temp, eff_p) =
                    g.sample_uv_temp_alt(lat, lon, alt_m, measured_pressure_hpa)?;
                Some((
                    u,
                    v,
                    temp,
                    eff_p,
                    g.header.model.clone(),
                    g.header.cycle_utc.clone(),
                ))
            }
            _ => None,
        }
    }

    pub fn sample_wind(
        &mut self,
        ts: i64,
        lat: f64,
        lon: f64,
        alt_m: f64,
        measured_pressure_hpa: Option<f64>,
    ) -> Option<WindSample> {
        let (u, v, temp, eff_p, model, cyc) =
            self.sample_uv_meta(ts, lat, lon, alt_m, measured_pressure_hpa)?;
        let (spd, heading_to, dir_from) = uv_to_wind(u, v);
        Some(WindSample {
            speed_kt: round1(spd * MS_TO_KT),
            dir_from_deg: round1(dir_from),
            heading_to_deg: round1(heading_to),
            temp_c: temp.map(round1),
            pressure_hpa: round1(eff_p),
            source: Some(model),
            grid_spacing_deg: Some(0.25),
            cycle_utc: Some(cyc),
            path_averaged: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sample_path_averaged_wind(
        &mut self,
        t1: i64,
        lat1: f64,
        lon1: f64,
        t2: i64,
        lat2: f64,
        lon2: f64,
        alt_m: f64,
    ) -> Option<WindSample> {
        let t_mid = t1 + (t2 - t1) / 2;
        let lat_mid = 0.5 * (lat1 + lat2);
        let mut dlon = lon2 - lon1;
        if dlon > 180.0 {
            dlon -= 360.0;
        } else if dlon < -180.0 {
            dlon += 360.0;
        }
        let lon_mid = wrap_lon(lon1 + 0.5 * dlon);

        let w1 = self.sample_uv_meta(t1, lat1, lon1, alt_m, None);
        let wm = self.sample_uv_meta(t_mid, lat_mid, lon_mid, alt_m, None);
        let w2 = self.sample_uv_meta(t2, lat2, lon2, alt_m, None);

        let (u, v, temp, eff_p, model, cyc, path_avg) = match (w1, wm, w2) {
            (
                Some((u1, v1, tp1, p1, m, c)),
                Some((um, vm, tpm, pm, _, _)),
                Some((u2, v2, tp2, p2, _, _)),
            ) => {
                let u = (u1 + 2.0 * um + u2) * 0.25;
                let v = (v1 + 2.0 * vm + v2) * 0.25;
                let p = (p1 + 2.0 * pm + p2) * 0.25;
                let t = tpm.or(tp2).or(tp1);
                (u, v, t, p, m, c, true)
            }
            (_, Some((um, vm, tpm, pm, m, c)), _) => (um, vm, tpm, pm, m, c, false),
            (_, _, Some((u2, v2, tp2, p2, m, c))) => (u2, v2, tp2, p2, m, c, false),
            (Some((u1, v1, tp1, p1, m, c)), _, _) => (u1, v1, tp1, p1, m, c, false),
            _ => return None,
        };
        let (spd, heading_to, dir_from) = uv_to_wind(u, v);
        Some(WindSample {
            speed_kt: round1(spd * MS_TO_KT),
            dir_from_deg: round1(dir_from),
            heading_to_deg: round1(heading_to),
            temp_c: temp.map(round1),
            pressure_hpa: round1(eff_p),
            source: Some(model),
            grid_spacing_deg: Some(0.25),
            cycle_utc: Some(cyc),
            path_averaged: Some(path_avg),
        })
    }

    pub fn nearest_step_grid(&mut self, now_ts: i64) -> Option<NativeStepGrid> {
        let best_ts = self
            .steps
            .keys()
            .copied()
            .min_by_key(|&t| (t - now_ts).abs())?;
        self.get_step(best_ts).cloned()
    }

    pub fn advect_float_48h(
        &mut self,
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
        let dt_s = 3600.0;
        let deg_per_m_lat = 1.0 / 111_320.0;

        for h in 0..=hours {
            let Some((u1, v1, _, _, _, _)) = self.sample_uv_meta(ts, lat, lon, alt_m, None) else {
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
            let cos_lat1 = lat.to_radians().cos().abs().max(0.15);
            let mid_lat = (lat + 0.5 * v1 * dt_s * deg_per_m_lat).clamp(-82.0, 82.0);
            let mid_lon = wrap_lon(lon + 0.5 * u1 * dt_s * deg_per_m_lat / cos_lat1);
            let mid_ts = ts + 1800;

            let (u2, v2) = self
                .sample_uv_meta(mid_ts, mid_lat, mid_lon, alt_m, None)
                .map(|(u, v, _, _, _, _)| (u, v))
                .unwrap_or((u1, v1));
            let cos_lat2 = mid_lat.to_radians().cos().abs().max(0.15);
            lat = (lat + v2 * dt_s * deg_per_m_lat).clamp(-82.0, 82.0);
            lon = wrap_lon(lon + u2 * dt_s * deg_per_m_lat / cos_lat2);
            ts += 3600;
        }
        out
    }
}
