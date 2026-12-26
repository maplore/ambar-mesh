use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::Utc;
use clap::{Parser, Subcommand};
use reqwest::Client;
use serde::Serialize;
use tracing::{error, info, warn};

use ambar_core::analysis::{compute_disagreement_report, compute_reception_blindspots};
use ambar_core::archive::{
    compare_models_significance, compute_sample_stats, FloatArchiveInput, TimeSeriesArchive,
    OUTLIER_CUTOFF_KT,
};
use ambar_core::geo::{
    haversine_km, is_physically_reachable, isa_pressure_hpa, latlon_to_maidenhead,
    parallel_circumference_km, planetary_zone, round1, round2, wind_error_metrics, MS_TO_KT,
};
use ambar_core::model::{
    BalloonSummary, BalloonTrackFile, FleetSnapshot, FleetStats, MissionCounts, ModelComparison,
    ModelScoreboard, Rs41ValidationSummary, SondeSummary, StatusReport, TrackPoint, UploaderHit,
    WindSample,
};
use ambar_core::native_grib::NativeWindStore;
use ambar_core::sondehub::{
    downsample_points, enrich_track_drift, fetch_amateur_balloons, fetch_radiosondes, RawBalloon,
};
use ambar_core::wspr::{enrich_wspr_drift, fetch_wspr_data, merge_wspr_into_sondehub};

#[derive(Parser, Debug)]
#[command(
    name = "ambar-ingest",
    about = "Ambar Mesh global upper-air live telemetry ingestor (native 0.25° GRIB2)"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    Run {
        #[arg(long, env = "AMBAR_OUT_DIR", default_value = "./web/data")]
        out_dir: PathBuf,
        #[arg(long, env = "AMBAR_CACHE_DIR", default_value = "./cache")]
        cache_dir: PathBuf,
        #[arg(long, env = "AMBAR_ARCHIVE_DIR", default_value = "./archive")]
        archive_dir: PathBuf,
        #[arg(long, default_value_t = 7200)]
        wind_ttl_secs: i64,
        #[arg(long, default_value_t = 21600)]
        cube_ttl_secs: i64,
        #[arg(long, default_value_t = false)]
        allow_rate_wait: bool,
    },
    ExportCsv {
        #[arg(long, env = "AMBAR_ARCHIVE_DIR", default_value = "./archive")]
        archive_dir: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 30)]
        days: i64,
    },
}

/// Part 1.1 fix: Carry each balloon's summary and its own track points together in ONE struct.
/// Never pair summaries and tracks by position across separate vectors!
#[derive(Debug, Clone)]
pub struct EvaluatedBalloon {
    pub summary: BalloonSummary,
    pub points: Vec<TrackPoint>,
}

pub fn sort_evaluated_balloons(items: &mut [EvaluatedBalloon]) {
    items.sort_by(|a, b| {
        (b.summary.alt_source == "telemetry")
            .cmp(&(a.summary.alt_source == "telemetry"))
            .then_with(|| b.summary.last_seen_ts.cmp(&a.summary.last_seen_ts))
    });
}

fn write_json_atomic<T: Serialize>(path: &Path, val: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec(val)?;
    fs::write(&tmp, bytes)?;
    fs::rename(tmp, path)?;
    Ok(())
}

fn read_rss_kb() -> Option<u64> {
    let text = fs::read_to_string("/proc/self/status").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kb = rest.split_whitespace().next()?.parse::<u64>().ok()?;
            return Some(kb);
        }
    }
    None
}

fn load_history(path: &Path) -> HashMap<String, Vec<TrackPoint>> {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn merge_history(
    hist: &mut HashMap<String, Vec<TrackPoint>>,
    balloons: &mut [RawBalloon],
    now_ts: i64,
) {
    let cutoff = now_ts - 72 * 3600;
    for b in balloons.iter_mut() {
        let grace_km = if b.alt_source == "telemetry" {
            25.0
        } else {
            150.0
        };
        if let Some(prev_pts) = hist.get(&b.slug) {
            let mut combined: Vec<TrackPoint> = prev_pts
                .iter()
                .filter(|p| p.ts >= cutoff)
                .cloned()
                .collect();
            for np in &b.points {
                if combined.iter().all(|ep| (ep.ts - np.ts).abs() >= 60) {
                    combined.push(np.clone());
                }
            }
            combined.sort_by_key(|p| p.ts);

            // Enforce physical <= 250 kt continuity against the latest live point
            if let Some(live_last) = b.points.last() {
                let mut filtered: Vec<TrackPoint> = Vec::with_capacity(combined.len());
                for p in combined {
                    if is_physically_reachable(
                        p.lat,
                        p.lon,
                        p.ts,
                        live_last.lat,
                        live_last.lon,
                        live_last.ts,
                        grace_km * 2.0,
                    ) {
                        if let Some(prev) = filtered.last() {
                            if !is_physically_reachable(
                                prev.lat, prev.lon, prev.ts, p.lat, p.lon, p.ts, grace_km,
                            ) {
                                continue;
                            }
                        }
                        filtered.push(p);
                    }
                }
                if !filtered.is_empty() {
                    let mut deduped = downsample_points(filtered, 220);
                    if b.alt_source == "telemetry" {
                        enrich_track_drift(&mut deduped);
                    } else {
                        enrich_wspr_drift(&mut deduped);
                    }
                    b.points = deduped;
                }
            }
        }
        hist.insert(b.slug.clone(), b.points.clone());
    }
    hist.retain(|_, pts| pts.last().map(|p| p.ts >= cutoff).unwrap_or(false));
}

fn compare_wind(
    obs_kt: Option<f64>,
    obs_deg: Option<f64>,
    ecmwf: Option<WindSample>,
    gfs: Option<WindSample>,
) -> ModelComparison {
    let mut cmp = ModelComparison {
        ecmwf: ecmwf.clone(),
        gfs: gfs.clone(),
        ..Default::default()
    };
    if let Some(okt) = obs_kt {
        let obs_ms = okt / MS_TO_KT;
        if let Some(odeg) = obs_deg {
            if let Some(ref e) = ecmwf {
                let m = wind_error_metrics(obs_ms, odeg, e.speed_kt / MS_TO_KT, e.dir_from_deg);
                cmp.err_ecmwf_vec_kt = Some(round1(m.err_vec_kt));
                cmp.err_ecmwf_spd_kt = Some(round1(m.err_spd_kt));
                cmp.err_ecmwf_deg = Some(round1(m.err_deg));
            }
            if let Some(ref g) = gfs {
                let m = wind_error_metrics(obs_ms, odeg, g.speed_kt / MS_TO_KT, g.dir_from_deg);
                cmp.err_gfs_vec_kt = Some(round1(m.err_vec_kt));
                cmp.err_gfs_spd_kt = Some(round1(m.err_spd_kt));
                cmp.err_gfs_deg = Some(round1(m.err_deg));
            }
        } else {
            if let Some(ref e) = ecmwf {
                cmp.err_ecmwf_spd_kt = Some(round1(okt - e.speed_kt));
            }
            if let Some(ref g) = gfs {
                cmp.err_gfs_spd_kt = Some(round1(okt - g.speed_kt));
            }
        }
    }
    cmp
}

/// Evaluate a balloon track point strictly on native 0.25° ECMWF & GFS GRIB2 grids.
/// When a 90–180 min drift segment `(obs_from_ts, obs_from_lat, obs_from_lon)` is present,
/// compare against the model wind averaged along the exact same trajectory segment!
fn sample_point_one_model(pt: &TrackPoint, store: &mut NativeWindStore) -> Option<WindSample> {
    match (pt.obs_from_ts, pt.obs_from_lat, pt.obs_from_lon) {
        (Some(t1), Some(lat1), Some(lon1)) if pt.ts > t1 => {
            store.sample_path_averaged_wind(t1, lat1, lon1, pt.ts, pt.lat, pt.lon, pt.alt_m)
        }
        _ => store.sample_wind(pt.ts, pt.lat, pt.lon, pt.alt_m, None),
    }
}

/// Validate the entire wind-matching pipeline against operational Vaisala RS41 radiosondes.
fn calc_rs41_validation(sondes: &[SondeSummary]) -> Option<Rs41ValidationSummary> {
    let mut e_errs = Vec::new();
    let mut g_errs = Vec::new();
    let mut mod_diffs = Vec::new();
    let mut outliers_excluded = 0usize;

    for s in sondes {
        if s.phase == "burst_float" {
            continue;
        }
        let is_rs41 = s.manufacturer.to_ascii_lowercase().contains("vaisala")
            || s.sonde_type.to_ascii_uppercase().contains("RS41");
        if !is_rs41 {
            continue;
        }
        let err_e = s.models.err_ecmwf_vec_kt;
        let err_g = s.models.err_gfs_vec_kt;
        if err_e.is_none() && err_g.is_none() {
            continue;
        }
        if err_e.map(|v| v > OUTLIER_CUTOFF_KT).unwrap_or(false)
            || err_g.map(|v| v > OUTLIER_CUTOFF_KT).unwrap_or(false)
        {
            outliers_excluded += 1;
            continue;
        }
        if let Some(e) = err_e {
            e_errs.push(e);
        }
        if let Some(g) = err_g {
            g_errs.push(g);
        }
        if let (Some(em), Some(gm)) = (s.models.ecmwf.as_ref(), s.models.gfs.as_ref()) {
            let diff = wind_error_metrics(
                em.speed_kt / MS_TO_KT,
                em.heading_to_deg,
                gm.speed_kt / MS_TO_KT,
                gm.dir_from_deg,
            );
            mod_diffs.push(diff.err_vec_kt);
        }
    }

    let n = e_errs.len().max(g_errs.len());
    if n == 0 {
        return None;
    }
    let es = compute_sample_stats(&e_errs);
    let gs = compute_sample_stats(&g_errs);
    let model_diff_mae_kt = if mod_diffs.is_empty() {
        None
    } else {
        Some(round1(
            mod_diffs.iter().sum::<f64>() / mod_diffs.len() as f64,
        ))
    };
    let better = compare_models_significance(es.mae, es.ci95, gs.mae, gs.ci95, n);

    Some(Rs41ValidationSummary {
        n_sondes: n,
        outliers_excluded,
        ecmwf_mae_kt: es.mae,
        ecmwf_rmse_kt: es.rmse,
        ecmwf_ci95_kt: es.ci95,
        gfs_mae_kt: gs.mae,
        gfs_rmse_kt: gs.rmse,
        gfs_ci95_kt: gs.ci95,
        model_diff_mae_kt,
        better_model: better,
        published_reference_note: "Published WMO/ECMWF operational 250 hPa Vaisala RS41 short-range vector error reference (NH winter): ~3.0–5.0 m/s RMSVE (~6–10 kt RMS, ~5–7.5 kt MAE). Significantly higher scores indicate grid or coordinate matching faults.".to_string(),
    })
}

/// Part 2 fix: Headline scoreboard with independent craft count, 95% CIs, P50/P90,
/// explicit outlier exclusion count, uncertainty-aware model comparison, and RS41 validation.
fn calc_scoreboard(balloons: &[BalloonSummary], sondes: &[SondeSummary]) -> ModelScoreboard {
    let mut e_errs = Vec::new();
    let mut g_errs = Vec::new();
    let mut craft_ids: HashSet<&str> = HashSet::new();
    let mut outliers_excluded = 0usize;
    let mut high_err = 0usize;

    // Prefer balloons with steady >= 85 min baseline (or true GPS <= 0.5 km precision)
    let has_steady = balloons.iter().any(|b| {
        b.alt_source == "telemetry"
            && b.models.err_ecmwf_vec_kt.is_some()
            && (b.obs_baseline_min.unwrap_or(0.0) >= 85.0
                || b.obs_uncertainty_kt.unwrap_or(99.0) <= 2.5)
    });

    for b in balloons {
        if b.alt_source != "telemetry" {
            continue;
        }
        if has_steady
            && b.obs_baseline_min.unwrap_or(0.0) < 85.0
            && b.obs_uncertainty_kt.unwrap_or(99.0) > 2.5
        {
            continue;
        }
        let err_e = b.models.err_ecmwf_vec_kt;
        let err_g = b.models.err_gfs_vec_kt;
        if err_e.is_none() && err_g.is_none() {
            continue;
        }
        if err_e.map(|v| v > OUTLIER_CUTOFF_KT).unwrap_or(false)
            || err_g.map(|v| v > OUTLIER_CUTOFF_KT).unwrap_or(false)
        {
            outliers_excluded += 1;
            continue;
        }
        craft_ids.insert(&b.id);
        if let Some(e) = err_e {
            e_errs.push(e);
            if e > 15.0 {
                high_err += 1;
            }
        }
        if let Some(g) = err_g {
            g_errs.push(g);
        }
    }

    let es = compute_sample_stats(&e_errs);
    let gs = compute_sample_stats(&g_errs);
    let unique_crafts = craft_ids.len();
    let better = compare_models_significance(es.mae, es.ci95, gs.mae, gs.ci95, unique_crafts);
    let rs41_validation = calc_rs41_validation(sondes);

    ModelScoreboard {
        samples: e_errs.len().max(g_errs.len()),
        unique_crafts,
        outliers_excluded,
        ecmwf_mae_kt: es.mae,
        ecmwf_rmse_kt: es.rmse,
        ecmwf_ci95_kt: es.ci95,
        ecmwf_p50_kt: es.p50,
        ecmwf_p90_kt: es.p90,
        gfs_mae_kt: gs.mae,
        gfs_rmse_kt: gs.rmse,
        gfs_ci95_kt: gs.ci95,
        gfs_p50_kt: gs.p50,
        gfs_p90_kt: gs.p90,
        better_model: better,
        high_error_gt15kt: high_err,
        rs41_validation,
    }
}

fn rank_top_rx_links(uploaders: &[UploaderHit]) -> Vec<UploaderHit> {
    let mut ranked = uploaders.to_vec();
    ranked.sort_by(|a, b| {
        b.dist_km
            .unwrap_or(-1.0)
            .partial_cmp(&a.dist_km.unwrap_or(-1.0))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                b.snr
                    .unwrap_or(-99.0)
                    .partial_cmp(&a.snr.unwrap_or(-99.0))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    ranked.truncate(12);
    ranked
}

async fn run_ingest(
    out_dir: PathBuf,
    cache_dir: PathBuf,
    archive_dir: PathBuf,
    _wind_ttl_secs: i64,
    _cube_ttl_secs: i64,
    _allow_rate_wait: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let started = Instant::now();
    let now = Utc::now();
    let now_ts = now.timestamp();
    let generated_utc = now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);

    fs::create_dir_all(out_dir.join("tracks"))?;
    fs::create_dir_all(&cache_dir)?;

    let client = Client::builder()
        .user_agent("AmbarMesh-Ingest/0.3 (+https://ambarmesh.com)")
        .timeout(Duration::from_secs(60))
        .gzip(true)
        .build()?;

    let mut warnings: Vec<String> = Vec::new();

    // Open native 0.25° ECMWF IFS & NOAA GFS GRIB2 stores
    let mut ecmwf_store = NativeWindStore::open(&cache_dir, "ecmwf");
    let mut gfs_store = NativeWindStore::open(&cache_dir, "gfs");
    ecmwf_store.prune(now_ts);
    gfs_store.prune(now_ts);

    let (amateur_res, sondes_res, wspr_res, ecmwf_sync, gfs_sync) = tokio::join!(
        fetch_amateur_balloons(&client, now_ts),
        fetch_radiosondes(&client, now_ts),
        fetch_wspr_data(&client),
        ecmwf_store.sync_recent_steps(&client, now_ts, true),
        gfs_store.sync_recent_steps(&client, now_ts, false),
    );

    let (sh_balloons, sh_amateur_raw) = match amateur_res {
        Ok(v) => v,
        Err(e) => {
            warnings.push(format!("sondehub_amateur_err: {}", e));
            warn!(err = %e, "SondeHub amateur fetch failed");
            (Vec::new(), 0)
        }
    };

    let (mut sondes, sh_sondes_raw) = match sondes_res {
        Ok(v) => v,
        Err(e) => {
            warnings.push(format!("sondehub_sondes_err: {}", e));
            warn!(err = %e, "SondeHub radiosondes fetch failed");
            (Vec::new(), 0)
        }
    };

    let wspr_bundle = match wspr_res {
        Ok(v) => Some(v),
        Err(e) => {
            warnings.push(format!("wspr_live_err: {}", e));
            warn!(err = %e, "WSPR Live fetch failed");
            None
        }
    };

    let (ecmwf_fetched, mut ecmwf_cycle_utc) = match ecmwf_sync {
        Ok(v) => v,
        Err(e) => {
            warnings.push(format!("ecmwf_native_grib_err: {}", e));
            warn!(err = %e, "ECMWF native 0.25° GRIB2 sync failed");
            (0, None)
        }
    };
    let (gfs_fetched, mut gfs_cycle_utc) = match gfs_sync {
        Ok(v) => v,
        Err(e) => {
            warnings.push(format!("gfs_native_grib_err: {}", e));
            warn!(err = %e, "NOAA GFS native 0.25° GRIB2 sync failed");
            (0, None)
        }
    };

    let mut jet_valid_utc = None;
    let mut jet_grid_exported = None;
    let latest_ecmwf_step = ecmwf_store.nearest_step_grid(now_ts);
    if let Some(ref nearest_ecmwf) = latest_ecmwf_step {
        if ecmwf_cycle_utc.is_none() {
            ecmwf_cycle_utc = Some(nearest_ecmwf.header.cycle_utc.clone());
        }
        jet_valid_utc = Some(nearest_ecmwf.header.valid_utc.clone());
        // Export full 5-level 0.25° ECMWF step for ambar-mcp get_sky_above + CAT shear
        nearest_ecmwf.save_atomic(&out_dir.join("ecmwf_latest_native.bin"))?;
        // Export native 0.25° 250 hPa binary slice (4.15 MB) for ambar-mcp get_jet_stream_point!
        if let Some(native_jet) = nearest_ecmwf.export_native_jet_250() {
            native_jet.save_atomic(&out_dir.join("jet_250_native.bin"))?;
        }
        // Export explicitly labelled 12° visual grid strictly for globe particle animation!
        if let Some(visual_grid) = nearest_ecmwf.export_visual_jet_grid(250) {
            write_json_atomic(&out_dir.join("jet_250.json"), &visual_grid)?;
            jet_grid_exported = Some(visual_grid);
        }
    } else {
        warnings.push("ecmwf_native_grid_missing".to_string());
    }
    let latest_gfs_step = gfs_store.nearest_step_grid(now_ts);
    if let Some(ref nearest_gfs) = latest_gfs_step {
        if gfs_cycle_utc.is_none() {
            gfs_cycle_utc = Some(nearest_gfs.header.cycle_utc.clone());
        }
        nearest_gfs.save_atomic(&out_dir.join("gfs_latest_native.bin"))?;
    }

    let sondehub_count_init = sh_balloons.len();
    let wspr_tracks = wspr_bundle
        .as_ref()
        .map(|w| w.tracks.clone())
        .unwrap_or_default();
    let mut balloons = merge_wspr_into_sondehub(sh_balloons, wspr_tracks);

    let hist_path = cache_dir.join("track_history.json");
    let mut hist = load_history(&hist_path);
    merge_history(&mut hist, &mut balloons, now_ts);
    if let Err(e) = write_json_atomic(&hist_path, &hist) {
        warn!(err = %e, "failed to save track history cache");
    }

    // Build RX lookup table so SondeHub uploader callsigns without uploader_position still get coords
    let rx_stations = wspr_bundle
        .as_ref()
        .map(|w| w.rx_stations.clone())
        .unwrap_or_default();
    let rx_coords: HashMap<String, (f64, f64)> = rx_stations
        .iter()
        .map(|r| (r.callsign.to_ascii_uppercase(), (r.lat, r.lon)))
        .collect();

    // Two-pass evaluation: sample ALL balloons + sondes against ECMWF first (keeping steps warm in RAM),
    // compute 48h advection, free ECMWF RAM, then sample ALL against GFS!
    let mut balloon_ecmwf_last: Vec<Option<WindSample>> = vec![None; balloons.len()];
    let mut balloon_gfs_last: Vec<Option<WindSample>> = vec![None; balloons.len()];
    let mut balloon_forecasts: Vec<Vec<ambar_core::model::ForecastPoint>> =
        vec![Vec::new(); balloons.len()];

    for (bi, b) in balloons.iter_mut().enumerate() {
        let n_pts = b.points.len();
        for (idx, pt) in b.points.iter_mut().enumerate() {
            let e = sample_point_one_model(pt, &mut ecmwf_store);
            if let Some(ref ew) = e {
                pt.ecmwf_kt = Some(ew.speed_kt);
                pt.ecmwf_deg = Some(ew.heading_to_deg);
                let c = compare_wind(pt.obs_kt, pt.obs_deg, Some(ew.clone()), None);
                pt.err_ecmwf_kt = c.err_ecmwf_vec_kt;
            }
            if idx + 1 == n_pts {
                balloon_ecmwf_last[bi] = e;
            }
        }
        if let Some(last) = b.points.last() {
            balloon_forecasts[bi] =
                ecmwf_store.advect_float_48h(now_ts, last.lat, last.lon, last.alt_m, 48);
        }
    }
    let mut sonde_ecmwf: Vec<Option<WindSample>> = vec![None; sondes.len()];
    for (si, s) in sondes.iter().enumerate() {
        if let (Some(wlat), Some(wlon), Some(eval_alt), Some(eval_ts)) =
            (s.wind_lat, s.wind_lon, s.wind_alt_m, s.wind_ts)
        {
            if s.obs_kt.is_some() && s.obs_deg.is_some() {
                sonde_ecmwf[si] =
                    ecmwf_store.sample_wind(eval_ts, wlat, wlon, eval_alt, s.wind_pressure_hpa);
            }
        }
    }
    ecmwf_store.clear_ram();

    for (bi, b) in balloons.iter_mut().enumerate() {
        let n_pts = b.points.len();
        for (idx, pt) in b.points.iter_mut().enumerate() {
            let g = sample_point_one_model(pt, &mut gfs_store);
            if let Some(ref gw) = g {
                pt.gfs_kt = Some(gw.speed_kt);
                pt.gfs_deg = Some(gw.heading_to_deg);
                let c = compare_wind(pt.obs_kt, pt.obs_deg, None, Some(gw.clone()));
                pt.err_gfs_kt = c.err_gfs_vec_kt;
            }
            if idx + 1 == n_pts {
                balloon_gfs_last[bi] = g;
            }
        }
    }
    for (si, s) in sondes.iter_mut().enumerate() {
        if let (Some(wlat), Some(wlon), Some(eval_alt), Some(eval_ts)) =
            (s.wind_lat, s.wind_lon, s.wind_alt_m, s.wind_ts)
        {
            if s.obs_kt.is_some() && s.obs_deg.is_some() {
                let g = gfs_store.sample_wind(eval_ts, wlat, wlon, eval_alt, s.wind_pressure_hpa);
                s.models = compare_wind(s.obs_kt, s.obs_deg, sonde_ecmwf[si].take(), g);
            }
        }
    }
    gfs_store.clear_ram();

    // Part 1.1 fix: keep each balloon's summary AND points together inside EvaluatedBalloon!
    let mut evaluated: Vec<EvaluatedBalloon> = Vec::with_capacity(balloons.len());
    let mut valid_track_files: HashSet<String> = HashSet::new();

    for (bi, mut b) in balloons.into_iter().enumerate() {
        if b.points.is_empty() {
            continue;
        }
        let last_obs_kt = b.points.last().and_then(|p| p.obs_kt);
        let last_obs_deg = b.points.last().and_then(|p| p.obs_deg);
        let latest_cmp = compare_wind(
            last_obs_kt,
            last_obs_deg,
            balloon_ecmwf_last[bi].take(),
            balloon_gfs_last[bi].take(),
        );

        let cutoff_24h = now_ts - 24 * 3600;
        let mut dist_24h_km = 0.0;
        for w in b.points.windows(2) {
            if w[1].ts >= cutoff_24h {
                dist_24h_km += haversine_km(w[0].lat, w[0].lon, w[1].lat, w[1].lon);
            }
        }

        let last = b.points.last().unwrap().clone();
        for u in &mut b.uploaders {
            if u.lat.is_none() {
                if let Some(&(rlat, rlon)) = rx_coords.get(&u.callsign.to_ascii_uppercase()) {
                    u.lat = Some(rlat);
                    u.lon = Some(rlon);
                    u.dist_km = Some(round1(haversine_km(last.lat, last.lon, rlat, rlon)));
                }
            }
        }
        let top_rx_links = rank_top_rx_links(&b.uploaders);
        let max_rx_km = b
            .max_rx_km
            .into_iter()
            .chain(b.uploaders.iter().filter_map(|u| u.dist_km))
            .fold(None, |acc: Option<f64>, x| {
                Some(acc.map_or(x, |m| m.max(x)))
            });

        let forecast_48h = std::mem::take(&mut balloon_forecasts[bi]);

        let trail_stride = (b.points.len() / 36).max(1);
        let mut trail: Vec<[f64; 2]> = b
            .points
            .iter()
            .step_by(trail_stride)
            .map(|p| [round2(p.lon), round2(p.lat)])
            .collect();
        let last_pair = [round2(last.lon), round2(last.lat)];
        if trail.last() != Some(&last_pair) {
            trail.push(last_pair);
        }

        let est_laps = b.days_aloft.and_then(|d| {
            if d < 2 {
                return None;
            }
            let daily_km = if dist_24h_km > 250.0 {
                dist_24h_km
            } else {
                last.obs_kt.unwrap_or(28.0) * 1.852 * 24.0
            };
            let circ = parallel_circumference_km(last.lat);
            Some(round2((daily_km * d as f64) / circ))
        });

        let (zone, sparse) = planetary_zone(last.lat, last.lon);
        let max_err = latest_cmp
            .err_ecmwf_vec_kt
            .into_iter()
            .chain(latest_cmp.err_gfs_vec_kt)
            .fold(None, |acc: Option<f64>, x| {
                Some(acc.map_or(x, |m| m.max(x)))
            });

        // Part 4 fix: Require completed global lap (>= 1.0) for "circumnavigator";
        // otherwise use honest "stratospheric_float"!
        let mut missions = Vec::new();
        if est_laps.unwrap_or(0.0) >= 1.0 {
            missions.push("circumnavigator".to_string());
            missions.push("stratospheric_float".to_string());
        } else if last.alt_m >= 10_000.0 || b.days_aloft.unwrap_or(0) >= 3 || dist_24h_km >= 700.0 {
            missions.push("stratospheric_float".to_string());
        }
        if last.obs_kt.unwrap_or(0.0) >= 60.0 {
            missions.push("jet_core".to_string());
        }
        if b.alt_source == "telemetry" && max_err.unwrap_or(0.0) >= 12.0 {
            missions.push("model_divergence".to_string());
        }
        if sparse {
            missions.push("data_sparse".to_string());
        }

        let track_rel = format!("tracks/{}.json", b.slug);
        valid_track_files.insert(format!("{}.json", b.slug));

        let track_file = BalloonTrackFile {
            id: b.id.clone(),
            callsign: b.callsign.clone(),
            source: b.source.clone(),
            modulation: b.modulation.clone(),
            alt_source: b.alt_source.clone(),
            generated_utc: generated_utc.clone(),
            points: b.points,
            forecast_48h,
            forecast_source: Some("ecmwf_ifs_0p25_grib2".to_string()),
            forecast_grid_spacing_deg: Some(0.25),
            top_rx_links: top_rx_links.clone(),
        };
        write_json_atomic(&out_dir.join(&track_rel), &track_file)?;
        let fix_count = track_file.points.len();

        let age_min = ((now_ts - last.ts) / 60).max(0);
        let activity_status = if age_min <= 60 {
            "live_1h"
        } else if age_min <= 360 {
            "recent_6h"
        } else {
            "last_24h"
        };

        let summary = BalloonSummary {
            id: b.id,
            slug: b.slug,
            callsign: b.callsign,
            source: b.source,
            modulation: b.modulation,
            alt_source: b.alt_source,
            hardware_type: b.hardware_type,
            software_name: b.software_name,
            detail: b.detail,
            comment: b.comment,
            locator: latlon_to_maidenhead(last.lat, last.lon),
            lat: last.lat,
            lon: last.lon,
            alt_m: last.alt_m,
            pressure_hpa: round1(isa_pressure_hpa(last.alt_m)),
            temp_c: last.temp_c,
            batt_v: b.batt_v,
            sats: b.sats,
            power_dbm: b.power_dbm,
            obs_kt: last.obs_kt,
            obs_deg: last.obs_deg,
            obs_uncertainty_kt: last.obs_uncertainty_kt,
            obs_baseline_min: last.obs_baseline_min,
            days_aloft: b.days_aloft,
            est_laps,
            launch_date: b.launch_date,
            dist_24h_km: round1(dist_24h_km),
            fix_count,
            rx_count: b.rx_count,
            max_rx_km,
            snr: b.snr,
            frequency_mhz: b.frequency_mhz,
            uploaders: b.uploaders,
            top_rx_links,
            last_seen_ts: last.ts,
            last_seen_iso: last.iso,
            age_min,
            activity_status: activity_status.to_string(),
            zone: zone.to_string(),
            sparse_corridor: sparse,
            missions,
            models: latest_cmp,
            track_file: format!("data/{}", track_rel),
            trail,
        };

        evaluated.push(EvaluatedBalloon {
            summary,
            points: track_file.points,
        });
    }

    if let Ok(entries) = fs::read_dir(out_dir.join("tracks")) {
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                if name.ends_with(".json") && !valid_track_files.contains(name) {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }

    // Sort unified struct so each balloon's summary ALWAYS stays paired with its exact points!
    sort_evaluated_balloons(&mut evaluated);

    let summaries_ref: Vec<&BalloonSummary> = evaluated.iter().map(|e| &e.summary).collect();
    let summaries_owned: Vec<BalloonSummary> = summaries_ref.iter().map(|s| (*s).clone()).collect();
    let scoreboard = calc_scoreboard(&summaries_owned, &sondes);

    let active_1h_balloons = summaries_owned.iter().filter(|b| b.age_min <= 60).count();
    let active_6h_balloons = summaries_owned.iter().filter(|b| b.age_min <= 360).count();
    let balloons_24h = summaries_owned.len();
    let wspr_only_count = summaries_owned
        .iter()
        .filter(|b| b.source == "wspr_live")
        .count();
    let global_rx_count = wspr_bundle
        .as_ref()
        .map(|w| w.uniq_rx_24h as usize)
        .unwrap_or(rx_stations.len());

    let airborne_soundings = sondes.iter().filter(|s| s.airborne).count();
    let finished_soundings = sondes.len().saturating_sub(airborne_soundings);

    let circ_cnt = summaries_owned
        .iter()
        .filter(|b| b.missions.iter().any(|m| m == "circumnavigator"))
        .count();
    let strat_cnt = summaries_owned
        .iter()
        .filter(|b| b.missions.iter().any(|m| m == "stratospheric_float"))
        .count();
    let div_cnt = summaries_owned
        .iter()
        .filter(|b| b.missions.iter().any(|m| m == "model_divergence"))
        .count()
        + sondes
            .iter()
            .filter(|s| s.models.err_ecmwf_vec_kt.unwrap_or(0.0) >= 12.0)
            .count();
    let sparse_cnt = summaries_owned.iter().filter(|b| b.sparse_corridor).count()
        + sondes.iter().filter(|s| s.sparse_corridor).count();

    let stats = FleetStats {
        active_balloons: active_6h_balloons,
        active_1h_balloons,
        active_6h_balloons,
        balloons_24h,
        sondehub_balloons: sondehub_count_init,
        wspr_only_balloons: wspr_only_count,
        global_sondes_24h: sondes.len(),
        airborne_soundings,
        finished_soundings,
        global_wspr_rx_24h: global_rx_count,
        wspr_spots_24h: wspr_bundle.as_ref().map(|w| w.spots_24h).unwrap_or(0),
        missions: MissionCounts {
            all_nodes: balloons_24h + sondes.len() + rx_stations.len(),
            circumnavigators: circ_cnt,
            stratospheric_floats: strat_cnt,
            model_divergence: div_cnt,
            data_sparse: sparse_cnt,
            active_soundings: airborne_soundings,
            airborne_soundings,
            finished_soundings,
            rx_mesh: rx_stations.len(),
        },
        scoreboard: scoreboard.clone(),
    };

    let fleet = FleetSnapshot {
        schema_version: 3,
        generated_utc: generated_utc.clone(),
        stats,
        balloons: summaries_owned,
        sondes,
    };

    write_json_atomic(&out_dir.join("fleet.json"), &fleet)?;
    write_json_atomic(&out_dir.join("rx_stations.json"), &rx_stations)?;

    // Part 5 intelligence exports: global |ECMWF - GFS| disagreement + live tie-breakers, and reception blindspots
    if let (Some(ref ec_step), Some(ref gf_step)) = (&latest_ecmwf_step, &latest_gfs_step) {
        if let Some(dis) = compute_disagreement_report(
            &generated_utc,
            ec_step,
            gf_step,
            &fleet.balloons,
            &fleet.sondes,
        ) {
            info!(
                mean_diff_kt = dis.global_mean_kt,
                p95_diff_kt = dis.global_p95_kt,
                max_diff_kt = dis.global_max_kt,
                tie_breakers = dis.tie_breaker_counts.total_events,
                ecmwf_wins = dis.tie_breaker_counts.ecmwf_wins,
                gfs_wins = dis.tie_breaker_counts.gfs_wins,
                "exported global |ECMWF-GFS| disagreement & live tie-breakers"
            );
            write_json_atomic(&out_dir.join("disagreement.json"), &dis)?;
        }
    }
    let blindspots =
        compute_reception_blindspots(&generated_utc, &rx_stations, &fleet.sondes, &fleet.balloons);
    write_json_atomic(&out_dir.join("blindspots.json"), &blindspots)?;

    let ingest_ms = started.elapsed().as_millis() as u64;
    let rss_kb = read_rss_kb();

    // Durable embedded SQLite WAL + daily NDJSON append-only time-series archive
    // Built directly from `&evaluated` so summary & track points can NEVER misalign!
    let mut archive_stats = None;
    match TimeSeriesArchive::open(&archive_dir) {
        Ok(mut arch) => {
            let float_inputs: Vec<FloatArchiveInput<'_>> = evaluated
                .iter()
                .map(|ev| FloatArchiveInput {
                    summary: &ev.summary,
                    points: &ev.points,
                })
                .collect();
            match arch.record_ingest(
                now_ts,
                &generated_utc,
                &float_inputs,
                &fleet.sondes,
                &fleet.stats,
                jet_grid_exported.as_ref(),
                ingest_ms,
                rss_kb,
            ) {
                Ok(rec) => {
                    info!(
                        new_float_obs = rec.new_float_obs,
                        new_sonde_obs = rec.new_sonde_obs,
                        rejected_jumps = rec.rejected_jumps,
                        new_jet_snapshot = rec.new_jet_snapshot,
                        total_obs = rec.stats.total_obs,
                        ticks = rec.stats.benchmark_ticks,
                        db_kb = rec.stats.db_bytes / 1024,
                        "time-series archive updated"
                    );
                    archive_stats = Some(rec.stats);
                    match arch.export_timeseries(now_ts, &generated_utc) {
                        Ok(ts_snap) => {
                            write_json_atomic(&out_dir.join("timeseries.json"), &ts_snap)?;
                        }
                        Err(e) => {
                            warnings.push(format!("timeseries_export_err: {}", e));
                            warn!(err = %e, "failed to export timeseries.json");
                        }
                    }
                }
                Err(e) => {
                    warnings.push(format!("archive_record_err: {}", e));
                    warn!(err = %e, "failed to record ingest in time-series archive");
                }
            }
        }
        Err(e) => {
            warnings.push(format!("archive_open_err: {}", e));
            warn!(err = %e, "failed to open time-series archive");
        }
    }

    let status = StatusReport {
        generated_utc,
        ingest_ms,
        rss_kb,
        wspr_latest_utc: wspr_bundle.and_then(|w| w.latest_utc),
        wspr_spots_24h: fleet.stats.wspr_spots_24h,
        sondehub_amateur_raw: sh_amateur_raw,
        sondehub_sondes_raw: sh_sondes_raw,
        openmeteo_cache_hits: ecmwf_store.steps.len() + gfs_store.steps.len(),
        openmeteo_requests: ecmwf_fetched + gfs_fetched,
        ecmwf_cycle_utc,
        gfs_cycle_utc,
        wind_grid_spacing_deg: Some(0.25),
        jet_grid_valid_utc: jet_valid_utc,
        scoreboard,
        archive: archive_stats,
        warnings,
    };
    write_json_atomic(&out_dir.join("status.json"), &status)?;

    info!(
        balloons_24h = fleet.stats.balloons_24h,
        active_6h = fleet.stats.active_6h_balloons,
        active_1h = fleet.stats.active_1h_balloons,
        airborne_sondes = fleet.stats.airborne_soundings,
        total_sondes_24h = fleet.stats.global_sondes_24h,
        rx = rx_stations.len(),
        ingest_ms = ingest_ms,
        rss_kb = status.rss_kb.unwrap_or(0),
        "ambar-ingest completed (schema v3 · native 0.25° GRIB2)"
    );
    Ok(())
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    let res = match cli.cmd {
        Command::Run {
            out_dir,
            cache_dir,
            archive_dir,
            wind_ttl_secs,
            cube_ttl_secs,
            allow_rate_wait,
        } => {
            run_ingest(
                out_dir,
                cache_dir,
                archive_dir,
                wind_ttl_secs,
                cube_ttl_secs,
                allow_rate_wait,
            )
            .await
        }
        Command::ExportCsv {
            archive_dir,
            out,
            days,
        } => TimeSeriesArchive::open(&archive_dir)
            .and_then(|a| a.export_csv(&out, days))
            .map(|n| info!(rows = n, path = %out.display(), "exported verified time-series CSV"))
            .map_err(|e| Box::new(e) as Box<dyn std::error::Error>),
    };
    if let Err(e) = res {
        error!(err = %e, "ambar-ingest failed");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_eval_balloon(
        id: &str,
        alt_source: &str,
        ts: i64,
        lat: f64,
        lon: f64,
    ) -> EvaluatedBalloon {
        let pt = TrackPoint {
            ts,
            iso: format!("t{ts}"),
            lat,
            lon,
            alt_m: 13_000.0,
            temp_c: None,
            obs_kt: Some(60.0),
            obs_deg: Some(90.0),
            obs_uncertainty_kt: Some(1.2),
            obs_baseline_min: Some(120.0),
            obs_from_ts: None,
            obs_from_lat: None,
            obs_from_lon: None,
            pos_precision_km: Some(3.2),
            ecmwf_kt: Some(58.0),
            ecmwf_deg: Some(90.0),
            gfs_kt: Some(59.0),
            gfs_deg: Some(90.0),
            err_ecmwf_kt: Some(2.0),
            err_gfs_kt: Some(1.0),
            rx_count: Some(5),
            snr: Some(-18.0),
        };
        let summary = BalloonSummary {
            id: id.into(),
            slug: id.into(),
            callsign: id.into(),
            source: "sondehub".into(),
            modulation: "WSPR".into(),
            alt_source: alt_source.into(),
            hardware_type: None,
            software_name: None,
            detail: None,
            comment: None,
            locator: latlon_to_maidenhead(lat, lon),
            lat,
            lon,
            alt_m: 13_000.0,
            pressure_hpa: 165.0,
            temp_c: None,
            batt_v: None,
            sats: None,
            power_dbm: None,
            obs_kt: Some(60.0),
            obs_deg: Some(90.0),
            obs_uncertainty_kt: Some(1.2),
            obs_baseline_min: Some(120.0),
            days_aloft: Some(5),
            est_laps: Some(0.2),
            launch_date: None,
            dist_24h_km: 1500.0,
            fix_count: 1,
            rx_count: 5,
            max_rx_km: None,
            snr: None,
            frequency_mhz: None,
            uploaders: vec![],
            top_rx_links: vec![],
            last_seen_ts: ts,
            last_seen_iso: format!("t{ts}"),
            age_min: 5,
            activity_status: "live_1h".into(),
            zone: planetary_zone(lat, lon).0.into(),
            sparse_corridor: false,
            missions: vec!["stratospheric_float".into()],
            models: ModelComparison::default(),
            track_file: format!("data/tracks/{id}.json"),
            trail: vec![[lon, lat]],
        };
        EvaluatedBalloon {
            summary,
            points: vec![pt],
        }
    }

    /// Part 1.1 required regression test:
    /// Three balloons whose sort order differs from their processing order MUST preserve
    /// exact 1:1 pairing between each balloon's summary and its own track coordinates!
    #[test]
    fn part1_1_three_balloons_preserve_track_ownership_after_sort() {
        let mut items = vec![
            // Processed 1st, should sort 3rd (estimated_float)
            mk_eval_balloon("WSPR-EST", "estimated_float", 1_700_009_000, -33.9, 151.2),
            // Processed 2nd, should sort 2nd (telemetry, older)
            mk_eval_balloon("SP0LND-32", "telemetry", 1_700_001_000, 35.7, 139.7),
            // Processed 3rd, should sort 1st (telemetry, newest)
            mk_eval_balloon("GOL4", "telemetry", 1_700_005_000, 40.7, -74.0),
        ];
        sort_evaluated_balloons(&mut items);

        assert_eq!(items[0].summary.id, "GOL4");
        assert!((items[0].points[0].lat - 40.7).abs() < 1e-6);
        assert!((items[0].points[0].lon - (-74.0)).abs() < 1e-6);

        assert_eq!(items[1].summary.id, "SP0LND-32");
        assert!((items[1].points[0].lat - 35.7).abs() < 1e-6);
        assert!((items[1].points[0].lon - 139.7).abs() < 1e-6);

        assert_eq!(items[2].summary.id, "WSPR-EST");
        assert!((items[2].points[0].lat - (-33.9)).abs() < 1e-6);
        assert!((items[2].points[0].lon - 151.2).abs() < 1e-6);
    }
}
