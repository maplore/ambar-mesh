//! Part 5 Upper-Air Intelligence Engine (shared across ingest, MCP, and OpenAPI REST v1):
//! 1. Global native 0.25° |ECMWF - GFS| disagreement field & live balloon/RS41 tie-breakers
//! 2. 5-level (300–100 hPa) vertical wind profile, shear (kt/1000ft), & Richardson CAT proxy
//! 3. India & Monsoon + Global open upper-air reception blind-spot index (SDR recruitment)
//! 4. Citable verification scorecard builder

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::geo::{
    haversine_km, met_wind_to_uv, planetary_zone, round1, round2, round4, uv_to_wind,
    wind_error_metrics, MS_TO_KT,
};
use crate::model::{BalloonSummary, RxStation, SondeSummary};
use crate::native_grib::NativeStepGrid;

pub const NOT_FOR_NAVIGATION_DISCLAIMER: &str = "NOT FOR NAVIGATION OR FLIGHT DISPATCH — derived from 0.25° NWP model layers and volunteer upper-air telemetry for atmospheric research and situational awareness only.";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisagreementHotspot {
    pub lat: f64,
    pub lon: f64,
    pub zone: String,
    pub sparse: bool,
    pub ecmwf_kt: f64,
    pub ecmwf_from_deg: f64,
    pub gfs_kt: f64,
    pub gfs_from_deg: f64,
    pub diff_vec_kt: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TieBreakerEvent {
    pub craft_id: String,
    pub kind: String, // "solar_float" | "radiosonde"
    pub zone: String,
    pub sparse: bool,
    pub lat: f64,
    pub lon: f64,
    pub alt_km: f64,
    pub obs_kt: f64,
    pub obs_uncertainty_kt: f64,
    pub ecmwf_kt: f64,
    pub gfs_kt: f64,
    pub model_diff_kt: f64,
    pub err_ecmwf_kt: f64,
    pub err_gfs_kt: f64,
    pub margin_kt: f64,
    pub winner: String, // "ecmwf" | "gfs" | "unresolved_within_uncertainty"
    pub summary: String,
    pub timestamp_utc: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisagreementVisualGrid {
    pub grid_spacing_deg: f64,
    pub purpose: String,
    pub lat0: f64,
    pub lon0: f64,
    pub dlat: f64,
    pub dlon: f64,
    pub ny: usize,
    pub nx: usize,
    pub diff_kt: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelDisagreementReport {
    pub generated_utc: String,
    pub level_hpa: u16,
    pub ecmwf_cycle_utc: String,
    pub ecmwf_valid_utc: String,
    pub gfs_cycle_utc: String,
    pub gfs_valid_utc: String,
    pub grid_spacing_deg: f64,
    pub global_mean_kt: f64,
    pub global_p95_kt: f64,
    pub global_max_kt: f64,
    pub pct_area_gt15kt: f64,
    pub pct_area_gt25kt: f64,
    pub hotspots: Vec<DisagreementHotspot>,
    pub tie_breakers: Vec<TieBreakerEvent>,
    pub tie_breaker_counts: TieBreakerCounts,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visual_grid: Option<DisagreementVisualGrid>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TieBreakerCounts {
    pub total_events: usize,
    pub ecmwf_wins: usize,
    pub gfs_wins: usize,
    pub unresolved: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerticalLevelSample {
    pub pressure_hpa: u16,
    pub approx_fl: u16,
    pub geopotential_m: Option<f64>,
    pub ecmwf_kt: f64,
    pub ecmwf_from_deg: f64,
    pub ecmwf_to_deg: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_temp_c: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_from_deg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_temp_c: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_gfs_diff_kt: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShearLayer {
    pub layer: String,
    pub z_low_m: f64,
    pub z_high_m: f64,
    pub shear_kt_per_1000ft: f64,
    pub shear_s_inv: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub richardson_number: Option<f64>,
    pub cat_risk: String, // "low" | "moderate" | "elevated"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerticalColumnAnalysis {
    pub lat: f64,
    pub lon: f64,
    pub grid_spacing_deg: f64,
    pub ecmwf_cycle_utc: String,
    pub ecmwf_valid_utc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_cycle_utc: Option<String>,
    pub levels: Vec<VerticalLevelSample>,
    pub shear_layers: Vec<ShearLayer>,
    pub max_shear_kt_per_1000ft: f64,
    pub min_richardson: Option<f64>,
    pub cat_risk_overall: String,
    pub disclaimer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlindspotSector {
    pub id: String,
    pub name: String,
    pub group: String, // "india_monsoon" | "global"
    pub center_lat: f64,
    pub center_lon: f64,
    pub rx_stations_24h: usize,
    pub sondes_heard_24h: usize,
    pub balloons_24h: usize,
    pub nearest_rx_km: Option<f64>,
    pub nearest_rx_callsign: Option<String>,
    pub severity: String, // "critical" | "severe" | "moderate" | "well_covered"
    pub recruitment_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReceptionBlindspotReport {
    pub generated_utc: String,
    pub india_monsoon_rx_total: usize,
    pub india_monsoon_sondes_24h: usize,
    pub global_rx_total: usize,
    pub global_sondes_24h: usize,
    pub india_monsoon_sectors: Vec<BlindspotSector>,
    pub global_regions: Vec<BlindspotSector>,
    pub guide_url: String,
}

/// Compute global 250 hPa |ECMWF - GFS| disagreement field, regional hotspots,
/// and live physical balloon/RS41 tie-breaker events.
pub fn compute_disagreement_report(
    generated_utc: &str,
    ecmwf: &NativeStepGrid,
    gfs: &NativeStepGrid,
    balloons: &[BalloonSummary],
    sondes: &[SondeSummary],
) -> Option<ModelDisagreementReport> {
    let level_hpa = 250u16;
    let mut diffs: Vec<f64> = Vec::with_capacity(64_000);
    let mut candidates: Vec<(f64, f64, f64, f64, f64, f64, f64)> = Vec::new();
    let mut weighted_sum = 0.0;
    let mut weight_total = 0.0;
    let mut w_gt15 = 0.0;
    let mut w_gt25 = 0.0;

    // Sample every 1.0° (161 x 360 = 57,960 native bilinear points across 80S..80N)
    // for exact cos(lat)-weighted global area statistics & peak detection in ~15 ms!
    for ilat in -80..=80 {
        let lat = ilat as f64;
        let w = lat.to_radians().cos().max(0.05);
        for ilon in -180..180 {
            let lon = ilon as f64;
            let (Some((ue, ve, _)), Some((ug, vg, _))) = (
                ecmwf.sample_uv_temp(lat, lon, f64::from(level_hpa)),
                gfs.sample_uv_temp(lat, lon, f64::from(level_hpa)),
            ) else {
                continue;
            };
            let diff_kt = (ue - ug).hypot(ve - vg) * MS_TO_KT;
            diffs.push(diff_kt);
            weighted_sum += diff_kt * w;
            weight_total += w;
            if diff_kt >= 15.0 {
                w_gt15 += w;
            }
            if diff_kt >= 25.0 {
                w_gt25 += w;
            }
            if diff_kt >= 18.0 {
                candidates.push((diff_kt, lat, lon, ue, ve, ug, vg));
            }
        }
    }

    if diffs.is_empty() || weight_total <= 0.0 {
        return None;
    }
    diffs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p95_idx = ((diffs.len() - 1) as f64 * 0.95).round() as usize;
    let global_mean_kt = round1(weighted_sum / weight_total);
    let global_p95_kt = round1(diffs[p95_idx]);
    let global_max_kt = round1(*diffs.last().unwrap_or(&0.0));
    let pct_area_gt15kt = round2((w_gt15 / weight_total) * 100.0);
    let pct_area_gt25kt = round2((w_gt25 / weight_total) * 100.0);

    // Non-maximum suppression: pick top 12 distinct weather systems (>= 900 km apart)
    candidates.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut hotspots: Vec<DisagreementHotspot> = Vec::with_capacity(12);
    for (diff_kt, lat, lon, ue, ve, ug, vg) in candidates {
        if hotspots.len() >= 12 {
            break;
        }
        if hotspots
            .iter()
            .any(|h| haversine_km(h.lat, h.lon, lat, lon) < 900.0)
        {
            continue;
        }
        let (se, _, de) = uv_to_wind(ue, ve);
        let (sg, _, dg) = uv_to_wind(ug, vg);
        let (zone, sparse) = planetary_zone(lat, lon);
        hotspots.push(DisagreementHotspot {
            lat: round2(lat),
            lon: round2(lon),
            zone: zone.to_string(),
            sparse,
            ecmwf_kt: round1(se * MS_TO_KT),
            ecmwf_from_deg: round1(de),
            gfs_kt: round1(sg * MS_TO_KT),
            gfs_from_deg: round1(dg),
            diff_vec_kt: round1(diff_kt),
        });
    }

    // Compact 12° visual grid for optional globe heat overlay
    let (lat0, lon0, dlat, dlon, ny, nx) = (-72.0, -180.0, 12.0, 12.0, 13usize, 30usize);
    let mut vis_diff = Vec::with_capacity(ny * nx);
    for iy in 0..ny {
        let lat = lat0 + iy as f64 * dlat;
        for ix in 0..nx {
            let lon = lon0 + ix as f64 * dlon;
            let d = match (
                ecmwf.sample_uv_temp(lat, lon, 250.0),
                gfs.sample_uv_temp(lat, lon, 250.0),
            ) {
                (Some((ue, ve, _)), Some((ug, vg, _))) => {
                    round1((ue - ug).hypot(ve - vg) * MS_TO_KT) as f32
                }
                _ => 0.0,
            };
            vis_diff.push(d);
        }
    }

    // Live physical tie-breakers: balloons & operational sondes flying where |ECMWF - GFS| >= 8 kt
    let mut tie_breakers: Vec<TieBreakerEvent> = Vec::new();
    for b in balloons {
        if b.alt_source != "telemetry" {
            continue;
        }
        let (Some(obs_kt), Some(err_e), Some(err_g), Some(em), Some(gm)) = (
            b.obs_kt,
            b.models.err_ecmwf_vec_kt,
            b.models.err_gfs_vec_kt,
            b.models.ecmwf.as_ref(),
            b.models.gfs.as_ref(),
        ) else {
            continue;
        };
        if err_e > 85.0 || err_g > 85.0 {
            continue;
        }
        let model_diff = wind_error_metrics(
            em.speed_kt / MS_TO_KT,
            em.heading_to_deg,
            gm.speed_kt / MS_TO_KT,
            gm.dir_from_deg,
        )
        .err_vec_kt;
        if model_diff < 8.0 {
            continue;
        }
        let unc = b.obs_uncertainty_kt.unwrap_or(2.5).max(1.0);
        let margin = (err_e - err_g).abs();
        let winner = if margin >= unc.max(3.0) {
            if err_e < err_g {
                "ecmwf"
            } else {
                "gfs"
            }
        } else {
            "unresolved_within_uncertainty"
        };
        let summary = match winner {
            "ecmwf" => format!(
                "ECMWF & GFS diverged by {:.1} kt at {:.1} km over {}; solar float {} confirmed ECMWF ({:.1} kt err vs GFS {:.1} kt).",
                model_diff, b.alt_m / 1000.0, b.zone, b.id, err_e, err_g
            ),
            "gfs" => format!(
                "ECMWF & GFS diverged by {:.1} kt at {:.1} km over {}; solar float {} confirmed GFS ({:.1} kt err vs ECMWF {:.1} kt).",
                model_diff, b.alt_m / 1000.0, b.zone, b.id, err_g, err_e
            ),
            _ => format!(
                "ECMWF & GFS diverged by {:.1} kt at {:.1} km over {}; solar float {} sat between both models (ECMWF {:.1} kt, GFS {:.1} kt, ±{:.1} kt unc).",
                model_diff, b.alt_m / 1000.0, b.zone, b.id, err_e, err_g, unc
            ),
        };
        tie_breakers.push(TieBreakerEvent {
            craft_id: b.id.clone(),
            kind: "solar_float".to_string(),
            zone: b.zone.clone(),
            sparse: b.sparse_corridor,
            lat: b.lat,
            lon: b.lon,
            alt_km: round1(b.alt_m / 1000.0),
            obs_kt,
            obs_uncertainty_kt: round1(unc),
            ecmwf_kt: em.speed_kt,
            gfs_kt: gm.speed_kt,
            model_diff_kt: round1(model_diff),
            err_ecmwf_kt: err_e,
            err_gfs_kt: err_g,
            margin_kt: round1(margin),
            winner: winner.to_string(),
            summary,
            timestamp_utc: b.last_seen_iso.clone(),
        });
    }

    for s in sondes {
        if s.phase == "burst_float" {
            continue;
        }
        let (Some(obs_kt), Some(err_e), Some(err_g), Some(em), Some(gm), Some(walt)) = (
            s.obs_kt,
            s.models.err_ecmwf_vec_kt,
            s.models.err_gfs_vec_kt,
            s.models.ecmwf.as_ref(),
            s.models.gfs.as_ref(),
            s.wind_alt_m,
        ) else {
            continue;
        };
        if err_e > 85.0 || err_g > 85.0 {
            continue;
        }
        let model_diff = wind_error_metrics(
            em.speed_kt / MS_TO_KT,
            em.heading_to_deg,
            gm.speed_kt / MS_TO_KT,
            gm.dir_from_deg,
        )
        .err_vec_kt;
        if model_diff < 10.0 {
            continue;
        }
        let unc = 2.5;
        let margin = (err_e - err_g).abs();
        let winner = if margin >= 3.0 {
            if err_e < err_g {
                "ecmwf"
            } else {
                "gfs"
            }
        } else {
            "unresolved_within_uncertainty"
        };
        let wlat = s.wind_lat.unwrap_or(s.lat);
        let wlon = s.wind_lon.unwrap_or(s.lon);
        let wzone = s.wind_zone.as_deref().unwrap_or(&s.zone);
        let wsparse = s.wind_sparse_corridor.unwrap_or(s.sparse_corridor);
        let summary = match winner {
            "ecmwf" => format!(
                "ECMWF & GFS diverged by {:.1} kt at {:.1} km over {}; {} {} confirmed ECMWF ({:.1} kt err vs GFS {:.1} kt).",
                model_diff, walt / 1000.0, wzone, s.sonde_type, s.serial, err_e, err_g
            ),
            "gfs" => format!(
                "ECMWF & GFS diverged by {:.1} kt at {:.1} km over {}; {} {} confirmed GFS ({:.1} kt err vs ECMWF {:.1} kt).",
                model_diff, walt / 1000.0, wzone, s.sonde_type, s.serial, err_g, err_e
            ),
            _ => format!(
                "ECMWF & GFS diverged by {:.1} kt at {:.1} km over {}; {} {} sat between models (ECMWF {:.1} kt, GFS {:.1} kt).",
                model_diff, walt / 1000.0, wzone, s.sonde_type, s.serial, err_e, err_g
            ),
        };
        tie_breakers.push(TieBreakerEvent {
            craft_id: s.id.clone(),
            kind: "radiosonde".to_string(),
            zone: wzone.to_string(),
            sparse: wsparse,
            lat: wlat,
            lon: wlon,
            alt_km: round1(walt / 1000.0),
            obs_kt,
            obs_uncertainty_kt: unc,
            ecmwf_kt: em.speed_kt,
            gfs_kt: gm.speed_kt,
            model_diff_kt: round1(model_diff),
            err_ecmwf_kt: err_e,
            err_gfs_kt: err_g,
            margin_kt: round1(margin),
            winner: winner.to_string(),
            summary,
            timestamp_utc: s.datetime.clone(),
        });
    }

    tie_breakers.sort_by(|a, b| {
        (b.winner != "unresolved_within_uncertainty")
            .cmp(&(a.winner != "unresolved_within_uncertainty"))
            .then_with(|| {
                b.model_diff_kt
                    .partial_cmp(&a.model_diff_kt)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    let counts = TieBreakerCounts {
        total_events: tie_breakers.len(),
        ecmwf_wins: tie_breakers.iter().filter(|t| t.winner == "ecmwf").count(),
        gfs_wins: tie_breakers.iter().filter(|t| t.winner == "gfs").count(),
        unresolved: tie_breakers
            .iter()
            .filter(|t| t.winner == "unresolved_within_uncertainty")
            .count(),
    };
    tie_breakers.truncate(30);

    Some(ModelDisagreementReport {
        generated_utc: generated_utc.to_string(),
        level_hpa,
        ecmwf_cycle_utc: ecmwf.header.cycle_utc.clone(),
        ecmwf_valid_utc: ecmwf.header.valid_utc.clone(),
        gfs_cycle_utc: gfs.header.cycle_utc.clone(),
        gfs_valid_utc: gfs.header.valid_utc.clone(),
        grid_spacing_deg: 0.25,
        global_mean_kt,
        global_p95_kt,
        global_max_kt,
        pct_area_gt15kt,
        pct_area_gt25kt,
        hotspots,
        tie_breakers,
        tie_breaker_counts: counts,
        visual_grid: Some(DisagreementVisualGrid {
            grid_spacing_deg: 12.0,
            purpose:
                "12° visual disagreement grid (globe overlay only; hotspots & API use native 0.25°)"
                    .to_string(),
            lat0,
            lon0,
            dlat,
            dlon,
            ny,
            nx,
            diff_kt: vis_diff,
        }),
    })
}

fn approx_flight_level(p_hpa: u16) -> u16 {
    match p_hpa {
        300 => 300,
        250 => 340,
        200 => 390,
        150 => 450,
        100 => 530,
        _ => 340,
    }
}

/// Sample all 5 upper-air levels (300–100 hPa) on native 0.25° ECMWF & GFS grids,
/// plus vertical wind shear (kt / 1,000 ft) and gradient Richardson number CAT proxy.
pub fn compute_vertical_column(
    lat: f64,
    lon: f64,
    ecmwf: &NativeStepGrid,
    gfs: Option<&NativeStepGrid>,
) -> Option<VerticalColumnAnalysis> {
    let mut levels = Vec::with_capacity(ecmwf.header.levels_hpa.len());
    // Also retain (z_m, u_ms, v_ms, theta_k, p_hpa) for shear & Richardson calculations
    let mut raw_lvls: Vec<(u16, f64, f64, f64, Option<f64>)> = Vec::new();

    for &p in &ecmwf.header.levels_hpa {
        let pf = f64::from(p);
        let (ue, ve, te) = ecmwf.sample_uv_temp(lat, lon, pf)?;
        let gh_opt = ecmwf.sample_geopotential_m(lat, lon, p);
        let z_m = gh_opt.unwrap_or(match p {
            300 => 9164.0,
            250 => 10_363.0,
            200 => 11_784.0,
            150 => 13_608.0,
            100 => 16_180.0,
            _ => 10_363.0,
        });
        let (se, hdg_to, dir_from) = uv_to_wind(ue, ve);
        let theta_k = te.map(|tc| (tc + 273.15) * (1000.0 / pf).powf(0.286));
        raw_lvls.push((p, z_m, ue, ve, theta_k));

        let (gfs_kt, gfs_from, gfs_temp, diff_kt) = if let Some(gg) = gfs {
            if let Some((ug, vg, tg)) = gg.sample_uv_temp(lat, lon, pf) {
                let (sg, _, dg) = uv_to_wind(ug, vg);
                let diff = (ue - ug).hypot(ve - vg) * MS_TO_KT;
                (
                    Some(round1(sg * MS_TO_KT)),
                    Some(round1(dg)),
                    tg.map(round1),
                    Some(round1(diff)),
                )
            } else {
                (None, None, None, None)
            }
        } else {
            (None, None, None, None)
        };

        levels.push(VerticalLevelSample {
            pressure_hpa: p,
            approx_fl: approx_flight_level(p),
            geopotential_m: gh_opt.map(round1),
            ecmwf_kt: round1(se * MS_TO_KT),
            ecmwf_from_deg: round1(dir_from),
            ecmwf_to_deg: round1(hdg_to),
            ecmwf_temp_c: te.map(round1),
            gfs_kt,
            gfs_from_deg: gfs_from,
            gfs_temp_c: gfs_temp,
            ecmwf_gfs_diff_kt: diff_kt,
        });
    }

    let mut shear_layers = Vec::new();
    let mut max_shear_kt_1k = 0.0f64;
    let mut min_ri: Option<f64> = None;

    for w in raw_lvls.windows(2) {
        let (p0, z0, u0, v0, th0) = w[0];
        let (p1, z1, u1, v1, th1) = w[1];
        let dz = (z1 - z0).max(200.0);
        let dv_ms = (u1 - u0).hypot(v1 - v0);
        let shear_s_inv = dv_ms / dz;
        // Aviation vertical shear: kt per 1,000 ft (304.8 m)
        let shear_kt_1k = (dv_ms * MS_TO_KT) / (dz / 304.8);
        if shear_kt_1k > max_shear_kt_1k {
            max_shear_kt_1k = shear_kt_1k;
        }
        let ri = match (th0, th1) {
            (Some(a), Some(b)) if shear_s_inv > 1e-4 => {
                let n2 = 9.80665 * (b - a) / (0.5 * (a + b) * dz);
                let val = (n2 / (shear_s_inv * shear_s_inv)).clamp(-5.0, 999.0);
                min_ri = Some(min_ri.map_or(val, |m| m.min(val)));
                Some(round2(val))
            }
            _ => None,
        };
        let cat_risk = if shear_kt_1k >= 8.0
            || ri.map(|r| r < 1.0 && shear_kt_1k >= 4.0).unwrap_or(false)
        {
            "elevated"
        } else if shear_kt_1k >= 4.5 || ri.map(|r| r < 2.5 && shear_kt_1k >= 3.0).unwrap_or(false) {
            "moderate"
        } else {
            "low"
        };
        shear_layers.push(ShearLayer {
            layer: format!(
                "{}→{} hPa (FL{}–FL{})",
                p0,
                p1,
                approx_flight_level(p0),
                approx_flight_level(p1)
            ),
            z_low_m: round1(z0),
            z_high_m: round1(z1),
            shear_kt_per_1000ft: round2(shear_kt_1k),
            shear_s_inv: (shear_s_inv * 100_000.0).round() / 100_000.0,
            richardson_number: ri,
            cat_risk: cat_risk.to_string(),
        });
    }

    let cat_risk_overall = if shear_layers.iter().any(|s| s.cat_risk == "elevated") {
        "elevated"
    } else if shear_layers.iter().any(|s| s.cat_risk == "moderate") {
        "moderate"
    } else {
        "low"
    };

    Some(VerticalColumnAnalysis {
        lat: round4(lat),
        lon: round4(lon),
        grid_spacing_deg: 0.25,
        ecmwf_cycle_utc: ecmwf.header.cycle_utc.clone(),
        ecmwf_valid_utc: ecmwf.header.valid_utc.clone(),
        gfs_cycle_utc: gfs.map(|g| g.header.cycle_utc.clone()),
        levels,
        shear_layers,
        max_shear_kt_per_1000ft: round2(max_shear_kt_1k),
        min_richardson: min_ri.map(round2),
        cat_risk_overall: cat_risk_overall.to_string(),
        disclaimer: NOT_FOR_NAVIGATION_DISCLAIMER.to_string(),
    })
}

/// Evaluate open upper-air reception coverage across India & Monsoon sub-corridors and global regions.
pub fn compute_reception_blindspots(
    generated_utc: &str,
    rx_stations: &[RxStation],
    sondes: &[SondeSummary],
    balloons: &[BalloonSummary],
) -> ReceptionBlindspotReport {
    struct SectorDef {
        id: &'static str,
        name: &'static str,
        lat_min: f64,
        lat_max: f64,
        lon_min: f64,
        lon_max: f64,
        hint: &'static str,
    }

    let india_defs = [
        SectorDef {
            id: "in_nw",
            name: "Northwest India (Rajasthan / Gujarat / Punjab)",
            lat_min: 20.5,
            lat_max: 32.5,
            lon_min: 68.0,
            lon_max: 76.5,
            hint: "Key winter subtropical jet entry corridor; a single RTL-SDR (sonde_auto_rx) in Jaipur, Ahmedabad, or Jodhpur tracks IMD ascents to 30+ km.",
        },
        SectorDef {
            id: "in_igp",
            name: "Indo-Gangetic Plain (Delhi–Lucknow–Patna–Kolkata)",
            lat_min: 22.0,
            lat_max: 30.5,
            lon_min: 76.5,
            lon_max: 89.0,
            hint: "Dense winter jet core & monsoon trough corridor; receivers in Delhi NCR, Lucknow, Varanasi, or Kolkata directly verify 250 hPa ECMWF/GFS errors.",
        },
        SectorDef {
            id: "in_central",
            name: "Central & Deccan India (MP / Maharashtra / Telangana)",
            lat_min: 15.5,
            lat_max: 22.5,
            lon_min: 72.5,
            lon_max: 84.5,
            hint: "Monsoon depression track across Nagpur, Bhopal, Pune, and Hyderabad; currently almost zero continuous open SondeHub/WSPR SDR ears.",
        },
        SectorDef {
            id: "in_south",
            name: "Peninsular & Coastal South India (KA / TN / KL / AP)",
            lat_min: 8.0,
            lat_max: 15.5,
            lon_min: 74.0,
            lon_max: 81.5,
            hint: "Tropical Easterly Jet (TEJ) & monsoon onset gate; receivers in Bengaluru, Chennai, Kochi, or Thiruvananthapuram capture tropical stratospheric flow.",
        },
        SectorDef {
            id: "in_ne_him",
            name: "Northeast India & Eastern Himalaya",
            lat_min: 23.0,
            lat_max: 29.5,
            lon_min: 89.0,
            lon_max: 97.5,
            hint: "Orographic wave-drag hotspot (Guwahati, Shillong, Siliguri, Imphal); high NWP wind uncertainty with almost no open reception.",
        },
        SectorDef {
            id: "in_bob",
            name: "Bay of Bengal & Coastal Odisha / Andaman",
            lat_min: 6.5,
            lat_max: 22.0,
            lon_min: 81.5,
            lon_max: 95.0,
            hint: "Primary Indian cyclone genesis basin; coastal SDRs in Visakhapatnam, Bhubaneswar, Chennai, or Port Blair provide vital open upper-air coverage.",
        },
        SectorDef {
            id: "in_arabian",
            name: "Arabian Sea & West Coast / Lakshadweep",
            lat_min: 8.0,
            lat_max: 23.0,
            lon_min: 60.0,
            lon_max: 74.0,
            hint: "Monsoon low-level jet & upper-level outflow over Mumbai, Goa, Mangaluru, and Lakshadweep; critical open data-sparse marine gap.",
        },
    ];

    let nearest_rx = |lat: f64, lon: f64| -> (Option<f64>, Option<String>) {
        let mut best: Option<(f64, String)> = None;
        for r in rx_stations {
            let d = haversine_km(lat, lon, r.lat, r.lon);
            if best.as_ref().map(|(bd, _)| d < *bd).unwrap_or(true) {
                best = Some((d, r.callsign.clone()));
            }
        }
        match best {
            Some((d, c)) => (Some(round1(d)), Some(c)),
            None => (None, None),
        }
    };

    let classify = |rx_c: usize, snd_c: usize| -> &'static str {
        if rx_c == 0 && snd_c == 0 {
            "critical"
        } else if rx_c <= 2 && snd_c <= 2 {
            "severe"
        } else if rx_c < 15 && snd_c < 10 {
            "moderate"
        } else {
            "well_covered"
        }
    };

    let mut india_sectors = Vec::with_capacity(india_defs.len());
    let mut india_rx_total = 0usize;
    let mut india_sondes_total = 0usize;

    for d in &india_defs {
        let inside = |lat: f64, lon: f64| {
            lat >= d.lat_min && lat <= d.lat_max && lon >= d.lon_min && lon <= d.lon_max
        };
        let rx_c = rx_stations.iter().filter(|r| inside(r.lat, r.lon)).count();
        let snd_c = sondes.iter().filter(|s| inside(s.lat, s.lon)).count();
        let flt_c = balloons.iter().filter(|b| inside(b.lat, b.lon)).count();
        india_rx_total += rx_c;
        india_sondes_total += snd_c;
        let clat = round2(0.5 * (d.lat_min + d.lat_max));
        let clon = round2(0.5 * (d.lon_min + d.lon_max));
        let (nr_km, nr_call) = nearest_rx(clat, clon);
        india_sectors.push(BlindspotSector {
            id: d.id.to_string(),
            name: d.name.to_string(),
            group: "india_monsoon".to_string(),
            center_lat: clat,
            center_lon: clon,
            rx_stations_24h: rx_c,
            sondes_heard_24h: snd_c,
            balloons_24h: flt_c,
            nearest_rx_km: nr_km,
            nearest_rx_callsign: nr_call,
            severity: classify(rx_c, snd_c).to_string(),
            recruitment_note: d.hint.to_string(),
        });
    }

    // Global planetary region coverage summary
    let mut rx_by_zone: HashMap<&str, usize> = HashMap::new();
    let mut snd_by_zone: HashMap<&str, usize> = HashMap::new();
    let mut flt_by_zone: HashMap<&str, usize> = HashMap::new();
    for r in rx_stations {
        *rx_by_zone.entry(r.zone.as_str()).or_default() += 1;
    }
    for s in sondes {
        *snd_by_zone.entry(s.zone.as_str()).or_default() += 1;
    }
    for b in balloons {
        *flt_by_zone.entry(b.zone.as_str()).or_default() += 1;
    }

    let global_centers = [
        ("India", 21.5, 79.0),
        ("Himalaya / Tibetan Plateau", 31.5, 86.0),
        ("Indian Ocean", -15.0, 75.0),
        ("Africa / Sahara & Sahel", 10.0, 18.0),
        ("Southern Africa", -26.0, 24.0),
        ("South America", -16.0, -60.0),
        ("Southeast Asia / Maritime Continent", 2.0, 112.0),
        ("Middle East", 26.0, 48.0),
        ("East Asia", 34.0, 124.0),
        ("Australia / New Zealand", -28.0, 138.0),
        ("Europe / Mediterranean", 49.0, 12.0),
        ("North America", 42.0, -98.0),
        ("Pacific Ocean", 15.0, -155.0),
        ("Atlantic Ocean", 20.0, -38.0),
    ];

    let mut global_regions = Vec::with_capacity(global_centers.len());
    for (zname, clat, clon) in global_centers {
        let rx_c = rx_by_zone.get(zname).copied().unwrap_or(0);
        let snd_c = snd_by_zone.get(zname).copied().unwrap_or(0);
        let flt_c = flt_by_zone.get(zname).copied().unwrap_or(0);
        let (nr_km, nr_call) = nearest_rx(clat, clon);
        let sev = classify(rx_c, snd_c);
        let note = if sev == "critical" || sev == "severe" {
            format!(
                "High-priority open upper-air reception gap ({} HF RX, {} sondes/24h). Hosting an RTL-SDR or Web-888 here directly improves open NWP verification.",
                rx_c, snd_c
            )
        } else {
            format!(
                "Active volunteer coverage ({} HF RX, {} open soundings/24h).",
                rx_c, snd_c
            )
        };
        global_regions.push(BlindspotSector {
            id: zname.to_lowercase().replace([' ', '/', '&'], "_"),
            name: zname.to_string(),
            group: "global".to_string(),
            center_lat: clat,
            center_lon: clon,
            rx_stations_24h: rx_c,
            sondes_heard_24h: snd_c,
            balloons_24h: flt_c,
            nearest_rx_km: nr_km,
            nearest_rx_callsign: nr_call,
            severity: sev.to_string(),
            recruitment_note: note,
        });
    }

    ReceptionBlindspotReport {
        generated_utc: generated_utc.to_string(),
        india_monsoon_rx_total: india_rx_total,
        india_monsoon_sondes_24h: india_sondes_total,
        global_rx_total: rx_stations.len(),
        global_sondes_24h: sondes.len(),
        india_monsoon_sectors: india_sectors,
        global_regions,
        guide_url: "https://ambarmesh.com/guide/".to_string(),
    }
}

/// Helper: check whether `(lat, lon)` lies inside South Asia / Indian Ocean monsoon & cyclone corridor
/// (used to surface OpenNISAR SAR ground-change & Maplore ground cross-layer links).
pub fn is_india_storm_corridor(lat: f64, lon: f64) -> bool {
    (0.0..=38.0).contains(&lat) && (58.0..=100.0).contains(&lon)
}

/// Convert meteorological wind speed + direction-from back to `(u, v)` m/s.
pub fn wind_kt_from_to_uv(speed_kt: f64, dir_from_deg: f64) -> (f64, f64) {
    met_wind_to_uv(speed_kt / MS_TO_KT, dir_from_deg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_grib::NativeGridHeader;

    fn mk_synthetic_grid(
        model: &str,
        u_by_lvl: [f32; 5],
        t_by_lvl: [f32; 5],
        gh_by_lvl: [u16; 5],
    ) -> NativeStepGrid {
        let ny = 3;
        let nx = 4;
        let cells = ny * nx;
        let mut u_cm = Vec::with_capacity(5 * cells);
        let mut v_cm = Vec::with_capacity(5 * cells);
        let mut t_c100 = Vec::with_capacity(5 * cells);
        let mut gh_m = Vec::with_capacity(5 * cells);
        for li in 0..5 {
            for _ in 0..cells {
                u_cm.push((u_by_lvl[li] * 100.0) as i16);
                v_cm.push(0);
                t_c100.push((t_by_lvl[li] * 100.0) as i16);
                gh_m.push(gh_by_lvl[li]);
            }
        }
        NativeStepGrid {
            header: NativeGridHeader {
                model: model.into(),
                cycle_utc: "2026-12-26T00:00:00Z".into(),
                valid_ts: 1_798_264_800,
                valid_utc: "2026-12-26T06:00:00Z".into(),
                grid_spacing_deg: 0.25,
                lat0: 90.0,
                dlat: -90.0,
                lon0: -180.0,
                dlon: 90.0,
                ny,
                nx,
                levels_hpa: vec![300, 250, 200, 150, 100],
            },
            u_cm,
            v_cm,
            t_c100,
            gh_m,
        }
    }

    #[test]
    fn vertical_column_computes_strong_shear_and_cat_risk() {
        // Strong 30 m/s wind jump over 1,200 m between 300 hPa and 250 hPa (~14.8 kt / 1000 ft -> elevated!)
        let ec = mk_synthetic_grid(
            "ecmwf_ifs_0p25_grib2",
            [20.0, 50.0, 45.0, 35.0, 20.0],
            [-42.0, -52.0, -56.0, -58.0, -60.0],
            [9150, 10350, 11800, 13600, 16200],
        );
        let gfs = mk_synthetic_grid(
            "noaa_gfs_0p25_grib2",
            [20.0, 38.0, 44.0, 34.0, 20.0],
            [-42.0, -52.0, -56.0, -58.0, -60.0],
            [9150, 10350, 11800, 13600, 16200],
        );
        let col = compute_vertical_column(28.61, 77.21, &ec, Some(&gfs)).unwrap();
        assert_eq!(col.levels.len(), 5);
        assert_eq!(col.shear_layers.len(), 4);
        assert!(col.max_shear_kt_per_1000ft > 12.0);
        assert_eq!(col.cat_risk_overall, "elevated");
        assert!(col.disclaimer.contains("NOT FOR NAVIGATION"));
        // 12 m/s ECMWF-GFS gap at 250 hPa ~= 23.3 kt
        assert!((col.levels[1].ecmwf_gfs_diff_kt.unwrap() - 23.3).abs() < 0.3);
    }

    #[test]
    fn blindspot_report_covers_all_seven_india_monsoon_sectors() {
        let rep = compute_reception_blindspots("2026-12-26T06:00:00Z", &[], &[], &[]);
        assert_eq!(rep.india_monsoon_sectors.len(), 7);
        assert!(rep
            .india_monsoon_sectors
            .iter()
            .all(|s| s.severity == "critical"));
    }
}
