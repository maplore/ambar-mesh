use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::Utc;
use clap::{Parser, Subcommand};
use reqwest::Client;
use serde::Serialize;
use tracing::{error, info, warn};

use ambar_core::advect::GlobalWindCube;
use ambar_core::archive::{FloatArchiveInput, TimeSeriesArchive};
use ambar_core::geo::{
    haversine_km, isa_pressure_hpa, latlon_to_maidenhead, parallel_circumference_km,
    planetary_zone, round1, round2, uv_to_wind, wind_error_metrics, MS_TO_KT,
};
use ambar_core::model::{
    BalloonSummary, BalloonTrackFile, FleetSnapshot, FleetStats, MissionCounts, ModelComparison,
    ModelScoreboard, StatusReport, TrackPoint, WindSample,
};
use ambar_core::sondehub::{
    downsample_points, enrich_track_drift, fetch_amateur_balloons, fetch_radiosondes, RawBalloon,
};
use ambar_core::wind::{load_or_fetch_wind_cube, PointWindCache};
use ambar_core::wspr::{enrich_wspr_drift, fetch_wspr_data, merge_wspr_into_sondehub};

#[derive(Parser, Debug)]
#[command(
    name = "ambar-ingest",
    about = "Ambar Mesh global upper-air live telemetry ingestor"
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
            let mut deduped = downsample_points(combined, 220);
            if b.alt_source == "telemetry" {
                enrich_track_drift(&mut deduped);
            } else {
                enrich_wspr_drift(&mut deduped);
            }
            b.points = deduped;
        }
        hist.insert(b.slug.clone(), b.points.clone());
    }
    hist.retain(|_, pts| pts.last().map(|p| p.ts >= cutoff).unwrap_or(false));
}

fn sample_wind_with_fallback(
    point_cache: &PointWindCache,
    cube: Option<&GlobalWindCube>,
    model: &str,
    ts: i64,
    lat: f64,
    lon: f64,
    alt_m: f64,
) -> Option<WindSample> {
    if let Some(w) = point_cache.sample(model, ts, lat, lon, alt_m) {
        return Some(w);
    }
    if let Some(c) = cube {
        if let Some((u, v)) = c.sample_uv(ts, lat, lon, alt_m) {
            let (spd, heading_to, dir_from) = uv_to_wind(u, v);
            return Some(WindSample {
                speed_kt: round1(spd * MS_TO_KT),
                dir_from_deg: round1(dir_from),
                heading_to_deg: round1(heading_to),
                temp_c: None,
                pressure_hpa: round1(isa_pressure_hpa(alt_m)),
            });
        }
    }
    None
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

fn evaluate_point(
    pt: &mut TrackPoint,
    point_cache: &PointWindCache,
    ecmwf_cube: Option<&GlobalWindCube>,
    gfs_cube: Option<&GlobalWindCube>,
) -> ModelComparison {
    let ecmwf = sample_wind_with_fallback(
        point_cache,
        ecmwf_cube,
        "ecmwf_ifs025",
        pt.ts,
        pt.lat,
        pt.lon,
        pt.alt_m,
    );
    let gfs = sample_wind_with_fallback(
        point_cache,
        gfs_cube,
        "gfs_seamless",
        pt.ts,
        pt.lat,
        pt.lon,
        pt.alt_m,
    );

    if let Some(ref e) = ecmwf {
        pt.ecmwf_kt = Some(e.speed_kt);
        pt.ecmwf_deg = Some(e.heading_to_deg);
    }
    if let Some(ref g) = gfs {
        pt.gfs_kt = Some(g.speed_kt);
        pt.gfs_deg = Some(g.heading_to_deg);
    }

    let cmp = compare_wind(pt.obs_kt, pt.obs_deg, ecmwf, gfs);
    pt.err_ecmwf_kt = cmp.err_ecmwf_vec_kt;
    pt.err_gfs_kt = cmp.err_gfs_vec_kt;
    cmp
}

fn calc_scoreboard(balloons: &[BalloonSummary]) -> ModelScoreboard {
    let mut e_errs = Vec::new();
    let mut g_errs = Vec::new();
    let mut high_err = 0usize;

    for b in balloons {
        if b.alt_source != "telemetry" {
            continue;
        }
        if let Some(e) = b.models.err_ecmwf_vec_kt {
            e_errs.push(e);
            if e > 15.0 {
                high_err += 1;
            }
        }
        if let Some(g) = b.models.err_gfs_vec_kt {
            g_errs.push(g);
        }
    }

    let stats_of = |v: &[f64]| -> (Option<f64>, Option<f64>) {
        if v.is_empty() {
            return (None, None);
        }
        let n = v.len() as f64;
        let mae = v.iter().sum::<f64>() / n;
        let rmse = (v.iter().map(|x| x * x).sum::<f64>() / n).sqrt();
        (Some(round1(mae)), Some(round1(rmse)))
    };

    let (ecmwf_mae_kt, ecmwf_rmse_kt) = stats_of(&e_errs);
    let (gfs_mae_kt, gfs_rmse_kt) = stats_of(&g_errs);

    ModelScoreboard {
        samples: e_errs.len().max(g_errs.len()),
        ecmwf_mae_kt,
        ecmwf_rmse_kt,
        gfs_mae_kt,
        gfs_rmse_kt,
        high_error_gt15kt: high_err,
    }
}

async fn run_ingest(
    out_dir: PathBuf,
    cache_dir: PathBuf,
    archive_dir: PathBuf,
    wind_ttl_secs: i64,
    cube_ttl_secs: i64,
    allow_rate_wait: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let started = Instant::now();
    let now = Utc::now();
    let now_ts = now.timestamp();
    let generated_utc = now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);

    fs::create_dir_all(out_dir.join("tracks"))?;
    fs::create_dir_all(&cache_dir)?;

    let client = Client::builder()
        .user_agent("AmbarMesh-Ingest/0.2 (private-preview)")
        .timeout(Duration::from_secs(45))
        .gzip(true)
        .build()?;

    let mut warnings: Vec<String> = Vec::new();

    let (amateur_res, sondes_res, wspr_res) = tokio::join!(
        fetch_amateur_balloons(&client, now_ts),
        fetch_radiosondes(&client, now_ts),
        fetch_wspr_data(&client),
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

    // Global 6-hourly 4-level wind cubes (ECMWF + GFS)
    let ecmwf_cube_path = cache_dir.join("ecmwf_cube_cache.json");
    let (ecmwf_cube, reqs_e, refreshed_e) = match load_or_fetch_wind_cube(
        &client,
        "ecmwf_ifs025",
        &ecmwf_cube_path,
        now_ts,
        cube_ttl_secs,
        true,
        allow_rate_wait,
    )
    .await
    {
        Ok(v) => v,
        Err(e) => {
            warnings.push(format!("ecmwf_cube_err: {}", e));
            (None, 0, false)
        }
    };

    let gfs_cube_path = cache_dir.join("gfs_cube_cache.json");
    let allow_gfs_fetch = !refreshed_e || allow_rate_wait;
    let (gfs_cube, reqs_g, refreshed_g) = match load_or_fetch_wind_cube(
        &client,
        "gfs_seamless",
        &gfs_cube_path,
        now_ts,
        cube_ttl_secs,
        allow_gfs_fetch,
        allow_rate_wait,
    )
    .await
    {
        Ok(v) => v,
        Err(e) => {
            warnings.push(format!("gfs_cube_err: {}", e));
            (None, 0, false)
        }
    };

    let mut jet_valid_utc = None;
    let mut jet_grid_exported = None;
    if let Some(ref cube) = ecmwf_cube {
        if let Some(grid) = cube.export_jet_grid(now_ts, 250) {
            jet_valid_utc = Some(grid.valid_utc.clone());
            write_json_atomic(&out_dir.join("jet_250.json"), &grid)?;
            jet_grid_exported = Some(grid);
        }
    }

    // Exact upper-air point cache for active balloons (~55 cells, 2h TTL)
    let mut latest_coords: Vec<(f64, f64)> = Vec::new();
    for b in &balloons {
        if let Some(last) = b.points.last() {
            latest_coords.push((last.lat, last.lon));
        }
    }
    let point_cache_path = cache_dir.join("point_wind_cache.json");
    let mut point_cache = PointWindCache::load(&point_cache_path);
    point_cache.prune(now_ts);
    let (om_cache_hits, om_point_reqs) = if !refreshed_e && !refreshed_g || allow_rate_wait {
        point_cache
            .ensure_points(
                &client,
                &latest_coords,
                now_ts,
                wind_ttl_secs,
                allow_rate_wait,
            )
            .await
    } else {
        (0, 0)
    };
    if let Err(e) = point_cache.save_atomic(&point_cache_path) {
        warn!(err = %e, "failed to persist point wind cache");
    }

    // Build RX lookup table so SondeHub uploader callsigns without uploader_position still get coords!
    let rx_stations = wspr_bundle
        .as_ref()
        .map(|w| w.rx_stations.clone())
        .unwrap_or_default();
    let rx_coords: HashMap<String, (f64, f64)> = rx_stations
        .iter()
        .map(|r| (r.callsign.to_ascii_uppercase(), (r.lat, r.lon)))
        .collect();

    // Evaluate balloons, enrich uploader coords, classify planetary missions, emit tracks
    let mut summaries: Vec<BalloonSummary> = Vec::with_capacity(balloons.len());
    let mut archived_float_tracks: Vec<Vec<TrackPoint>> = Vec::with_capacity(balloons.len());
    let mut valid_track_files: HashSet<String> = HashSet::new();

    for mut b in balloons {
        if b.points.is_empty() {
            continue;
        }
        let mut latest_cmp = ModelComparison::default();
        let n_pts = b.points.len();
        for (idx, pt) in b.points.iter_mut().enumerate() {
            let cmp = evaluate_point(pt, &point_cache, ecmwf_cube.as_ref(), gfs_cube.as_ref());
            if idx + 1 == n_pts {
                latest_cmp = cmp;
            }
        }

        let cutoff_24h = now_ts - 24 * 3600;
        let mut dist_24h_km = 0.0;
        for w in b.points.windows(2) {
            if w[1].ts >= cutoff_24h {
                dist_24h_km += haversine_km(w[0].lat, w[0].lon, w[1].lat, w[1].lon);
            }
        }

        let last = b.points.last().unwrap().clone();
        // Fill missing uploader lat/lon from global WSPR RX index
        for u in &mut b.uploaders {
            if u.lat.is_none() {
                if let Some(&(rlat, rlon)) = rx_coords.get(&u.callsign.to_ascii_uppercase()) {
                    u.lat = Some(rlat);
                    u.lon = Some(rlon);
                    u.dist_km = Some(round1(haversine_km(last.lat, last.lon, rlat, rlon)));
                }
            }
        }
        let max_rx_km = b
            .max_rx_km
            .into_iter()
            .chain(b.uploaders.iter().filter_map(|u| u.dist_km))
            .fold(None, |acc: Option<f64>, x| {
                Some(acc.map_or(x, |m| m.max(x)))
            });

        let forecast_48h = ecmwf_cube
            .as_ref()
            .map(|c| c.advect_float(now_ts, last.lat, last.lon, last.alt_m, 48))
            .unwrap_or_default();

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

        let mut missions = Vec::new();
        if b.days_aloft.unwrap_or(0) >= 3 || dist_24h_km >= 700.0 || last.alt_m >= 10_500.0 {
            missions.push("circumnavigator".to_string());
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
        };
        write_json_atomic(&out_dir.join(&track_rel), &track_file)?;
        let fix_count = track_file.points.len();
        archived_float_tracks.push(track_file.points);

        let age_min = ((now_ts - last.ts) / 60).max(0);
        summaries.push(BalloonSummary {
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
            last_seen_ts: last.ts,
            last_seen_iso: last.iso,
            age_min,
            zone: zone.to_string(),
            sparse_corridor: sparse,
            missions,
            models: latest_cmp,
            track_file: format!("data/{}", track_rel),
            trail,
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

    // Sort globally: telemetry precision first, then freshness
    summaries.sort_by(|a, b| {
        (b.alt_source == "telemetry")
            .cmp(&(a.alt_source == "telemetry"))
            .then_with(|| b.last_seen_ts.cmp(&a.last_seen_ts))
    });

    // Score radiosondes strictly at their verified 8-15.5 km upper-air fix timestamp & altitude
    for s in sondes.iter_mut() {
        let (Some(eval_alt), Some(eval_ts)) = (s.wind_alt_m, s.wind_ts) else {
            continue;
        };
        if s.obs_kt.is_some() && s.obs_deg.is_some() {
            let e = sample_wind_with_fallback(
                &point_cache,
                ecmwf_cube.as_ref(),
                "ecmwf_ifs025",
                eval_ts,
                s.lat,
                s.lon,
                eval_alt,
            );
            let g = sample_wind_with_fallback(
                &point_cache,
                gfs_cube.as_ref(),
                "gfs_seamless",
                eval_ts,
                s.lat,
                s.lon,
                eval_alt,
            );
            s.models = compare_wind(s.obs_kt, s.obs_deg, e, g);
        }
    }

    let scoreboard = calc_scoreboard(&summaries);
    let wspr_only_count = summaries.iter().filter(|b| b.source == "wspr_live").count();
    let global_rx_count = wspr_bundle
        .as_ref()
        .map(|w| w.uniq_rx_24h as usize)
        .unwrap_or(rx_stations.len());

    let circ_cnt = summaries
        .iter()
        .filter(|b| b.missions.iter().any(|m| m == "circumnavigator"))
        .count();
    let div_cnt = summaries
        .iter()
        .filter(|b| b.missions.iter().any(|m| m == "model_divergence"))
        .count()
        + sondes
            .iter()
            .filter(|s| {
                s.phase != "burst_float" && s.models.err_ecmwf_vec_kt.unwrap_or(0.0) >= 25.0
            })
            .count();
    let sparse_cnt = summaries.iter().filter(|b| b.sparse_corridor).count()
        + sondes.iter().filter(|s| s.sparse_corridor).count();

    let stats = FleetStats {
        active_balloons: summaries.len(),
        sondehub_balloons: sondehub_count_init,
        wspr_only_balloons: wspr_only_count,
        global_sondes_24h: sondes.len(),
        global_wspr_rx_24h: global_rx_count,
        wspr_spots_24h: wspr_bundle.as_ref().map(|w| w.spots_24h).unwrap_or(0),
        missions: MissionCounts {
            all_nodes: summaries.len() + sondes.len() + rx_stations.len(),
            circumnavigators: circ_cnt,
            model_divergence: div_cnt,
            data_sparse: sparse_cnt,
            active_soundings: sondes.len(),
            rx_mesh: rx_stations.len(),
        },
        scoreboard: scoreboard.clone(),
    };

    let fleet = FleetSnapshot {
        schema_version: 2,
        generated_utc: generated_utc.clone(),
        stats,
        balloons: summaries,
        sondes,
    };

    write_json_atomic(&out_dir.join("fleet.json"), &fleet)?;
    write_json_atomic(&out_dir.join("rx_stations.json"), &rx_stations)?;

    let ingest_ms = started.elapsed().as_millis() as u64;
    let rss_kb = read_rss_kb();

    // Durable embedded SQLite WAL + daily NDJSON append-only time-series archive
    let mut archive_stats = None;
    match TimeSeriesArchive::open(&archive_dir) {
        Ok(mut arch) => {
            let float_inputs: Vec<FloatArchiveInput<'_>> = fleet
                .balloons
                .iter()
                .zip(archived_float_tracks.iter())
                .map(|(summary, points)| FloatArchiveInput { summary, points })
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
        openmeteo_cache_hits: om_cache_hits,
        openmeteo_requests: om_point_reqs + reqs_e + reqs_g,
        jet_grid_valid_utc: jet_valid_utc,
        scoreboard,
        archive: archive_stats,
        warnings,
    };
    write_json_atomic(&out_dir.join("status.json"), &status)?;

    info!(
        balloons = fleet.balloons.len(),
        sondes = fleet.sondes.len(),
        rx = rx_stations.len(),
        ingest_ms = ingest_ms,
        rss_kb = status.rss_kb.unwrap_or(0),
        "ambar-ingest completed (schema v2)"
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
