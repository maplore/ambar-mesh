use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection};
use serde::Serialize;
use thiserror::Error;
use tracing::warn;

use crate::geo::{is_physically_reachable, isa_pressure_hpa, planetary_zone, round1, round2};
use crate::model::{
    ArchiveStats, BalloonSummary, BenchmarkTickPoint, CorridorErrorSummary, FleetStats,
    HourlyErrorBucket, JetGrid, SondeSummary, TimeSeriesSnapshot, TrackPoint,
};

pub const OUTLIER_CUTOFF_KT: f64 = 85.0;

pub const METHODOLOGY_REVISION_NOTE: &str = "Methodology v0.3 (2026-12-26): Replaced coarse 12° Open-Meteo grid with native 0.25° ECMWF IFS & NOAA GFS GRIB2, fixed balloon track-to-summary pairing & radiosonde wind-fix coordinates, extended Maidenhead drift baseline to 90–180 min OLS with path-averaged comparison, and switched regional/hourly averages to independent per-craft statistics with 95% confidence intervals. Pre-2026-12-26 archive was retired and is not published here.";

#[derive(Debug, Error)]
pub enum ArchiveError {
    #[error("sqlite error: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SampleStats {
    pub n: usize,
    pub mae: Option<f64>,
    pub rmse: Option<f64>,
    pub ci95: Option<f64>,
    pub p50: Option<f64>,
    pub p90: Option<f64>,
}

/// Compute mean (MAE for unsigned errors), RMSE, 95% CI half-width (1.96 * s / sqrt(n)),
/// median (P50), and 90th percentile (P90) on independent samples.
pub fn compute_sample_stats(vals: &[f64]) -> SampleStats {
    let n = vals.len();
    if n == 0 {
        return SampleStats::default();
    }
    let nf = n as f64;
    let mean = vals.iter().sum::<f64>() / nf;
    let rmse = (vals.iter().map(|x| x * x).sum::<f64>() / nf).sqrt();
    let ci95 = if n >= 2 {
        let var = vals.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (nf - 1.0);
        Some(round1(1.96 * (var / nf).sqrt()))
    } else {
        None
    };
    let mut sorted = vals.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let quantile = |q: f64| -> f64 {
        let pos = q * (sorted.len() - 1) as f64;
        let lo = pos.floor() as usize;
        let hi = pos.ceil() as usize;
        let w = pos - lo as f64;
        round1(sorted[lo] * (1.0 - w) + sorted[hi] * w)
    };
    SampleStats {
        n,
        mae: Some(round1(mean)),
        rmse: Some(round1(rmse)),
        ci95,
        p50: Some(quantile(0.50)),
        p90: Some(quantile(0.90)),
    }
}

/// Call ECMWF or GFS better ONLY when the gap exceeds combined 95% CI uncertainty
/// and there are at least 3 independent crafts.
pub fn compare_models_significance(
    e_mae: Option<f64>,
    e_ci: Option<f64>,
    g_mae: Option<f64>,
    g_ci: Option<f64>,
    independent_crafts: usize,
) -> String {
    if independent_crafts < 3 {
        return "insufficient_data".to_string();
    }
    let (Some(em), Some(gm)) = (e_mae, g_mae) else {
        return "insufficient_data".to_string();
    };
    let (Some(ec), Some(gc)) = (e_ci, g_ci) else {
        return "insufficient_data".to_string();
    };
    let threshold = ec.hypot(gc).max(0.5);
    let diff = (em - gm).abs();
    if diff <= threshold {
        "tie_within_uncertainty".to_string()
    } else if em < gm {
        "ecmwf".to_string()
    } else {
        "gfs".to_string()
    }
}

pub fn format_span_label(span_hours: f64) -> String {
    if span_hours < 1.0 {
        "< 1h archive".to_string()
    } else if span_hours < 48.0 {
        format!("{:.1}h archive", span_hours)
    } else if span_hours < 163.2 {
        format!("{:.1}d archive (building to 7d)", span_hours / 24.0)
    } else {
        "7d rolling archive".to_string()
    }
}

#[derive(Debug, Serialize)]
struct NdjsonObs<'a> {
    craft_id: &'a str,
    kind: &'a str,
    callsign: &'a str,
    source: &'a str,
    alt_source: &'a str,
    ts: i64,
    iso: &'a str,
    lat: f64,
    lon: f64,
    alt_m: f64,
    pressure_hpa: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    temp_c: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    obs_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    obs_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ecmwf_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ecmwf_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gfs_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gfs_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    err_ecmwf_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    err_gfs_kt: Option<f64>,
    zone: &'a str,
    sparse: bool,
}

pub struct FloatArchiveInput<'a> {
    pub summary: &'a BalloonSummary,
    pub points: &'a [TrackPoint],
}

pub struct IngestRecordResult {
    pub new_float_obs: usize,
    pub new_sonde_obs: usize,
    pub rejected_jumps: usize,
    pub new_jet_snapshot: bool,
    pub stats: ArchiveStats,
}

pub struct TimeSeriesArchive {
    db_path: PathBuf,
    daily_dir: PathBuf,
    conn: Connection,
}

impl TimeSeriesArchive {
    pub fn open(archive_dir: &Path) -> Result<Self, ArchiveError> {
        fs::create_dir_all(archive_dir)?;
        let daily_dir = archive_dir.join("daily");
        fs::create_dir_all(&daily_dir)?;

        let db_path = archive_dir.join("ambar_ts.sqlite3");
        let conn = Connection::open(&db_path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;

        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS obs_verified (
                craft_id      TEXT NOT NULL,
                kind          TEXT NOT NULL,
                callsign      TEXT NOT NULL,
                source        TEXT NOT NULL,
                alt_source    TEXT NOT NULL,
                ts            INTEGER NOT NULL,
                iso           TEXT NOT NULL,
                lat           REAL NOT NULL,
                lon           REAL NOT NULL,
                alt_m         REAL NOT NULL,
                pressure_hpa  REAL NOT NULL,
                temp_c        REAL,
                obs_kt        REAL,
                obs_deg       REAL,
                ecmwf_kt      REAL,
                ecmwf_deg     REAL,
                gfs_kt        REAL,
                gfs_deg       REAL,
                err_ecmwf_kt  REAL,
                err_gfs_kt    REAL,
                zone          TEXT NOT NULL,
                sparse        INTEGER NOT NULL DEFAULT 0,
                rx_count      INTEGER,
                snr           REAL,
                PRIMARY KEY (craft_id, ts)
            );
            CREATE INDEX IF NOT EXISTS idx_obs_ts ON obs_verified (ts DESC);
            CREATE INDEX IF NOT EXISTS idx_obs_zone_ts ON obs_verified (zone, ts DESC);
            CREATE INDEX IF NOT EXISTS idx_obs_kind_ts ON obs_verified (kind, ts DESC);

            CREATE TABLE IF NOT EXISTS benchmark_ticks (
                ts                  INTEGER PRIMARY KEY,
                iso                 TEXT NOT NULL,
                active_balloons     INTEGER NOT NULL,
                sondehub_balloons   INTEGER NOT NULL,
                wspr_only_balloons  INTEGER NOT NULL,
                global_sondes_24h   INTEGER NOT NULL,
                global_rx_24h       INTEGER NOT NULL,
                wspr_spots_24h      INTEGER NOT NULL,
                samples             INTEGER NOT NULL,
                ecmwf_mae_kt        REAL,
                ecmwf_rmse_kt       REAL,
                gfs_mae_kt          REAL,
                gfs_rmse_kt         REAL,
                high_error_gt15kt   INTEGER NOT NULL,
                jet_peak_kt         REAL,
                ingest_ms           INTEGER NOT NULL,
                rss_kb              INTEGER
            );

            CREATE TABLE IF NOT EXISTS jet_snapshots (
                valid_utc     TEXT PRIMARY KEY,
                captured_ts   INTEGER NOT NULL,
                model         TEXT NOT NULL,
                level_hpa     INTEGER NOT NULL,
                speed_kt_max  REAL NOT NULL,
                payload_json  TEXT NOT NULL
            );
            "#,
        )?;

        Ok(Self {
            db_path,
            daily_dir,
            conn,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_ingest(
        &mut self,
        now_ts: i64,
        generated_utc: &str,
        floats: &[FloatArchiveInput<'_>],
        sondes: &[SondeSummary],
        fleet_stats: &FleetStats,
        jet_grid: Option<&JetGrid>,
        ingest_ms: u64,
        rss_kb: Option<u64>,
    ) -> Result<IngestRecordResult, ArchiveError> {
        let mut new_float_obs = 0usize;
        let mut new_sonde_obs = 0usize;
        let mut rejected_jumps = 0usize;
        let mut ndjson_by_day: HashMap<String, Vec<String>> = HashMap::new();

        {
            let tx = self.conn.transaction()?;
            let mut prev_stmt = tx.prepare_cached(
                "SELECT ts, lat, lon FROM obs_verified WHERE craft_id = ?1 AND ts <= ?2 ORDER BY ts DESC LIMIT 1",
            )?;
            let mut stmt = tx.prepare_cached(
                r#"
                INSERT OR IGNORE INTO obs_verified (
                    craft_id, kind, callsign, source, alt_source,
                    ts, iso, lat, lon, alt_m, pressure_hpa, temp_c,
                    obs_kt, obs_deg, ecmwf_kt, ecmwf_deg, gfs_kt, gfs_deg,
                    err_ecmwf_kt, err_gfs_kt, zone, sparse, rx_count, snr
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5,
                    ?6, ?7, ?8, ?9, ?10, ?11, ?12,
                    ?13, ?14, ?15, ?16, ?17, ?18,
                    ?19, ?20, ?21, ?22, ?23, ?24
                )
                "#,
            )?;

            // 1. Archive every physically consistent point on every active solar float track
            // Part 1.1 guard: reject any >250 kt jump within one craft against existing DB or previous fix!
            for f in floats {
                let s = f.summary;
                let grace_km = if s.alt_source == "telemetry" {
                    25.0
                } else {
                    150.0
                };
                let mut sorted_pts: Vec<&TrackPoint> = f.points.iter().collect();
                sorted_pts.sort_by_key(|p| p.ts);

                let mut last_accepted: Option<(i64, f64, f64)> = None;
                for pt in sorted_pts {
                    let db_prev: Option<(i64, f64, f64)> = prev_stmt
                        .query_row(params![s.id, pt.ts], |r| {
                            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                        })
                        .ok();

                    // Pick the most recent prior fix (either from DB or earlier in this batch)
                    let anchor = match (db_prev, last_accepted) {
                        (Some(a), Some(b)) => Some(if a.0 >= b.0 { a } else { b }),
                        (Some(a), None) => Some(a),
                        (None, Some(b)) => Some(b),
                        (None, None) => None,
                    };

                    if let Some((a_ts, a_lat, a_lon)) = anchor {
                        if a_ts != pt.ts
                            && !is_physically_reachable(
                                a_lat, a_lon, a_ts, pt.lat, pt.lon, pt.ts, grace_km,
                            )
                        {
                            rejected_jumps += 1;
                            warn!(
                                craft_id = %s.id,
                                prev_ts = a_ts,
                                curr_ts = pt.ts,
                                prev_lat = a_lat,
                                prev_lon = a_lon,
                                curr_lat = pt.lat,
                                curr_lon = pt.lon,
                                "rejected >250 kt jump in archive ingest"
                            );
                            continue;
                        }
                    }

                    let (zone, sparse) = planetary_zone(pt.lat, pt.lon);
                    let pressure_hpa = round1(isa_pressure_hpa(pt.alt_m));
                    let changed = stmt.execute(params![
                        s.id,
                        "float",
                        s.callsign,
                        s.source,
                        s.alt_source,
                        pt.ts,
                        pt.iso,
                        pt.lat,
                        pt.lon,
                        pt.alt_m,
                        pressure_hpa,
                        pt.temp_c,
                        pt.obs_kt,
                        pt.obs_deg,
                        pt.ecmwf_kt,
                        pt.ecmwf_deg,
                        pt.gfs_kt,
                        pt.gfs_deg,
                        pt.err_ecmwf_kt,
                        pt.err_gfs_kt,
                        zone,
                        if sparse { 1i32 } else { 0i32 },
                        pt.rx_count.map(i64::from),
                        pt.snr,
                    ])?;
                    last_accepted = Some((pt.ts, pt.lat, pt.lon));
                    if changed > 0 {
                        new_float_obs += 1;
                        let day_key = day_from_ts(pt.ts);
                        let line = serde_json::to_string(&NdjsonObs {
                            craft_id: &s.id,
                            kind: "float",
                            callsign: &s.callsign,
                            source: &s.source,
                            alt_source: &s.alt_source,
                            ts: pt.ts,
                            iso: &pt.iso,
                            lat: pt.lat,
                            lon: pt.lon,
                            alt_m: pt.alt_m,
                            pressure_hpa,
                            temp_c: pt.temp_c,
                            obs_kt: pt.obs_kt,
                            obs_deg: pt.obs_deg,
                            ecmwf_kt: pt.ecmwf_kt,
                            ecmwf_deg: pt.ecmwf_deg,
                            gfs_kt: pt.gfs_kt,
                            gfs_deg: pt.gfs_deg,
                            err_ecmwf_kt: pt.err_ecmwf_kt,
                            err_gfs_kt: pt.err_gfs_kt,
                            zone,
                            sparse,
                        })?;
                        ndjson_by_day.entry(day_key).or_default().push(line);
                    }
                }
            }

            // 2. Archive verified upper-air radiosonde fixes AT THE WIND FIX COORDINATES (Part 1.3!)
            for s in sondes {
                if s.phase == "burst_float" {
                    continue;
                }
                let (Some(eval_alt), Some(eval_ts)) = (s.wind_alt_m, s.wind_ts) else {
                    continue;
                };
                if s.obs_kt.is_none()
                    && s.models.err_ecmwf_vec_kt.is_none()
                    && s.models.err_gfs_vec_kt.is_none()
                {
                    continue;
                }
                let eval_lat = s.wind_lat.unwrap_or(s.lat);
                let eval_lon = s.wind_lon.unwrap_or(s.lon);
                let (fallback_zone, fallback_sparse) = planetary_zone(eval_lat, eval_lon);
                let eval_zone = s.wind_zone.as_deref().unwrap_or(fallback_zone);
                let eval_sparse = s.wind_sparse_corridor.unwrap_or(fallback_sparse);
                let pressure_hpa = s
                    .wind_pressure_hpa
                    .or_else(|| s.models.ecmwf.as_ref().map(|m| m.pressure_hpa))
                    .unwrap_or_else(|| round1(isa_pressure_hpa(eval_alt)));
                let eval_iso = iso_from_ts(eval_ts);
                let changed = stmt.execute(params![
                    s.id,
                    "sonde",
                    s.serial,
                    "sondehub_sonde",
                    "sonde_wind",
                    eval_ts,
                    eval_iso,
                    eval_lat,
                    eval_lon,
                    eval_alt,
                    pressure_hpa,
                    s.temp_c,
                    s.obs_kt,
                    s.obs_deg,
                    s.models.ecmwf.as_ref().map(|m| m.speed_kt),
                    s.models.ecmwf.as_ref().map(|m| m.heading_to_deg),
                    s.models.gfs.as_ref().map(|m| m.speed_kt),
                    s.models.gfs.as_ref().map(|m| m.heading_to_deg),
                    s.models.err_ecmwf_vec_kt,
                    s.models.err_gfs_vec_kt,
                    eval_zone,
                    if eval_sparse { 1i32 } else { 0i32 },
                    Some(s.uploaders.len() as i64),
                    s.snr,
                ])?;
                if changed > 0 {
                    new_sonde_obs += 1;
                    let day_key = day_from_ts(eval_ts);
                    let line = serde_json::to_string(&NdjsonObs {
                        craft_id: &s.id,
                        kind: "sonde",
                        callsign: &s.serial,
                        source: "sondehub_sonde",
                        alt_source: "sonde_wind",
                        ts: eval_ts,
                        iso: &eval_iso,
                        lat: eval_lat,
                        lon: eval_lon,
                        alt_m: eval_alt,
                        pressure_hpa,
                        temp_c: s.temp_c,
                        obs_kt: s.obs_kt,
                        obs_deg: s.obs_deg,
                        ecmwf_kt: s.models.ecmwf.as_ref().map(|m| m.speed_kt),
                        ecmwf_deg: s.models.ecmwf.as_ref().map(|m| m.heading_to_deg),
                        gfs_kt: s.models.gfs.as_ref().map(|m| m.speed_kt),
                        gfs_deg: s.models.gfs.as_ref().map(|m| m.heading_to_deg),
                        err_ecmwf_kt: s.models.err_ecmwf_vec_kt,
                        err_gfs_kt: s.models.err_gfs_vec_kt,
                        zone: eval_zone,
                        sparse: eval_sparse,
                    })?;
                    ndjson_by_day.entry(day_key).or_default().push(line);
                }
            }
            drop(stmt);
            drop(prev_stmt);

            // 3. Append 5-minute global benchmark tick
            tx.execute(
                r#"
                INSERT OR REPLACE INTO benchmark_ticks (
                    ts, iso, active_balloons, sondehub_balloons, wspr_only_balloons,
                    global_sondes_24h, global_rx_24h, wspr_spots_24h,
                    samples, ecmwf_mae_kt, ecmwf_rmse_kt, gfs_mae_kt, gfs_rmse_kt,
                    high_error_gt15kt, jet_peak_kt, ingest_ms, rss_kb
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5,
                    ?6, ?7, ?8,
                    ?9, ?10, ?11, ?12, ?13,
                    ?14, ?15, ?16, ?17
                )
                "#,
                params![
                    now_ts,
                    generated_utc,
                    fleet_stats.active_balloons as i64,
                    fleet_stats.sondehub_balloons as i64,
                    fleet_stats.wspr_only_balloons as i64,
                    fleet_stats.global_sondes_24h as i64,
                    fleet_stats.global_wspr_rx_24h as i64,
                    fleet_stats.wspr_spots_24h as i64,
                    fleet_stats.scoreboard.samples as i64,
                    fleet_stats.scoreboard.ecmwf_mae_kt,
                    fleet_stats.scoreboard.ecmwf_rmse_kt,
                    fleet_stats.scoreboard.gfs_mae_kt,
                    fleet_stats.scoreboard.gfs_rmse_kt,
                    fleet_stats.scoreboard.high_error_gt15kt as i64,
                    jet_grid.map(|g| f64::from(g.speed_kt_max)),
                    ingest_ms as i64,
                    rss_kb.map(|k| k as i64),
                ],
            )?;

            // 4. Archive each distinct 250 hPa ECMWF visual wind snapshot
            if let Some(grid) = jet_grid {
                let payload = serde_json::to_string(grid)?;
                tx.execute(
                    r#"
                    INSERT OR IGNORE INTO jet_snapshots (
                        valid_utc, captured_ts, model, level_hpa, speed_kt_max, payload_json
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                    "#,
                    params![
                        grid.valid_utc,
                        now_ts,
                        grid.model,
                        i64::from(grid.level_hpa),
                        f64::from(grid.speed_kt_max),
                        payload,
                    ],
                )?;
            }

            tx.commit()?;
        }

        // Flush newly-inserted deduplicated rows to daily NDJSON archive files
        for (day, lines) in ndjson_by_day {
            let path = self.daily_dir.join(format!("obs-{}.ndjson", day));
            let file = OpenOptions::new().create(true).append(true).open(path)?;
            let mut writer = BufWriter::new(file);
            for line in lines {
                writeln!(writer, "{}", line)?;
            }
            writer.flush()?;
        }

        let new_jet_snapshot = jet_grid
            .map(|g| {
                self.conn
                    .query_row(
                        "SELECT captured_ts = ?1 FROM jet_snapshots WHERE valid_utc = ?2",
                        params![now_ts, g.valid_utc],
                        |row| row.get::<_, i64>(0),
                    )
                    .unwrap_or(0)
                    == 1
            })
            .unwrap_or(false);

        let stats = self.stats()?;
        Ok(IngestRecordResult {
            new_float_obs,
            new_sonde_obs,
            rejected_jumps,
            new_jet_snapshot,
            stats,
        })
    }

    pub fn stats(&self) -> Result<ArchiveStats, ArchiveError> {
        let total_obs: u64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM obs_verified", [], |r| r.get(0))?;
        let float_obs: u64 = self.conn.query_row(
            "SELECT COUNT(*) FROM obs_verified WHERE kind = 'float'",
            [],
            |r| r.get(0),
        )?;
        let sonde_obs: u64 = self.conn.query_row(
            "SELECT COUNT(*) FROM obs_verified WHERE kind = 'sonde'",
            [],
            |r| r.get(0),
        )?;
        let verified_err_obs: u64 = self.conn.query_row(
            "SELECT COUNT(*) FROM obs_verified WHERE alt_source IN ('telemetry', 'sonde_wind') AND COALESCE(err_ecmwf_kt, 0) <= ?1 AND COALESCE(err_gfs_kt, 0) <= ?1 AND (err_ecmwf_kt IS NOT NULL OR err_gfs_kt IS NOT NULL)",
            params![OUTLIER_CUTOFF_KT],
            |r| r.get(0),
        )?;
        let outliers_excluded: u64 = self.conn.query_row(
            "SELECT COUNT(*) FROM obs_verified WHERE alt_source IN ('telemetry', 'sonde_wind') AND (COALESCE(err_ecmwf_kt, 0) > ?1 OR COALESCE(err_gfs_kt, 0) > ?1)",
            params![OUTLIER_CUTOFF_KT],
            |r| r.get(0),
        )?;
        let unique_crafts: u64 = self.conn.query_row(
            "SELECT COUNT(DISTINCT craft_id) FROM obs_verified",
            [],
            |r| r.get(0),
        )?;
        let benchmark_ticks: u64 =
            self.conn
                .query_row("SELECT COUNT(*) FROM benchmark_ticks", [], |r| r.get(0))?;
        let jet_snapshots: u64 =
            self.conn
                .query_row("SELECT COUNT(*) FROM jet_snapshots", [], |r| r.get(0))?;
        let (first_obs_iso, latest_obs_iso, min_ts, max_ts): (
            Option<String>,
            Option<String>,
            Option<i64>,
            Option<i64>,
        ) = self.conn.query_row(
            "SELECT MIN(iso), MAX(iso), MIN(ts), MAX(ts) FROM obs_verified",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;

        let actual_span_hours = match (min_ts, max_ts) {
            (Some(a), Some(b)) if b >= a => round1((b - a) as f64 / 3600.0),
            _ => 0.0,
        };
        let span_label = format_span_label(actual_span_hours);

        let db_bytes = fs::metadata(&self.db_path).map(|m| m.len()).unwrap_or(0)
            + fs::metadata(self.db_path.with_extension("sqlite3-wal"))
                .map(|m| m.len())
                .unwrap_or(0);

        let daily_files = fs::read_dir(&self.daily_dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("ndjson"))
                    .count()
            })
            .unwrap_or(0);

        Ok(ArchiveStats {
            db_bytes,
            total_obs,
            float_obs,
            sonde_obs,
            verified_err_obs,
            outliers_excluded,
            unique_crafts,
            benchmark_ticks,
            jet_snapshots,
            daily_files,
            first_obs_iso,
            latest_obs_iso,
            actual_span_hours,
            span_label,
        })
    }

    pub fn export_timeseries(
        &self,
        now_ts: i64,
        generated_utc: &str,
    ) -> Result<TimeSeriesSnapshot, ArchiveError> {
        let archive = self.stats()?;
        let cutoff_7d = now_ts - 7 * 86_400;
        let cutoff_24h = now_ts - 86_400;

        // Fetch verified telemetry/sonde rows in window once, then aggregate per-craft
        // so neighboring correlated fixes from one balloon NEVER inflate independence!
        #[derive(Default)]
        struct CraftAgg {
            e_sum: f64,
            e_n: usize,
            g_sum: f64,
            g_n: usize,
            eb_sum: f64,
            eb_n: usize,
            gb_sum: f64,
            gb_n: usize,
        }

        #[derive(Default)]
        struct HourAcc {
            n_obs: usize,
            outliers: usize,
            high_cnt: usize,
            crafts: HashMap<String, CraftAgg>,
        }

        #[derive(Default)]
        struct ZoneAcc {
            sparse: bool,
            n_obs: usize,
            outliers: usize,
            max_err: f64,
            crafts: HashMap<String, CraftAgg>,
        }

        let mut hourly_map: BTreeMap<i64, HourAcc> = BTreeMap::new();
        let mut zone_map: HashMap<String, ZoneAcc> = HashMap::new();
        let mut outliers_excluded_total = 0u64;

        let mut stmt = self.conn.prepare(
            r#"
            SELECT
                (ts / 3600) * 3600 AS bucket_ts,
                craft_id,
                zone,
                sparse,
                obs_kt,
                ecmwf_kt,
                gfs_kt,
                err_ecmwf_kt,
                err_gfs_kt
            FROM obs_verified
            WHERE ts >= ?1
              AND alt_source IN ('telemetry', 'sonde_wind')
              AND (err_ecmwf_kt IS NOT NULL OR err_gfs_kt IS NOT NULL)
            "#,
        )?;

        let rows = stmt.query_map(params![cutoff_7d], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)? != 0,
                r.get::<_, Option<f64>>(4)?,
                r.get::<_, Option<f64>>(5)?,
                r.get::<_, Option<f64>>(6)?,
                r.get::<_, Option<f64>>(7)?,
                r.get::<_, Option<f64>>(8)?,
            ))
        })?;

        for row in rows {
            let (bts, craft_id, zone, sparse, obs_kt, ecmwf_kt, gfs_kt, err_e, err_g) = row?;
            let is_outlier = err_e.map(|v| v > OUTLIER_CUTOFF_KT).unwrap_or(false)
                || err_g.map(|v| v > OUTLIER_CUTOFF_KT).unwrap_or(false);

            let h = hourly_map.entry(bts).or_default();
            let z = zone_map.entry(zone).or_default();
            if sparse {
                z.sparse = true;
            }

            if is_outlier {
                outliers_excluded_total += 1;
                h.outliers += 1;
                z.outliers += 1;
                continue;
            }

            h.n_obs += 1;
            z.n_obs += 1;

            let max_this = err_e.unwrap_or(0.0).max(err_g.unwrap_or(0.0));
            if max_this >= 15.0 {
                h.high_cnt += 1;
            }
            if max_this > z.max_err {
                z.max_err = max_this;
            }

            let update_craft = |c: &mut CraftAgg| {
                if let Some(e) = err_e {
                    c.e_sum += e;
                    c.e_n += 1;
                }
                if let Some(g) = err_g {
                    c.g_sum += g;
                    c.g_n += 1;
                }
                if let (Some(o), Some(em)) = (obs_kt, ecmwf_kt) {
                    c.eb_sum += o - em;
                    c.eb_n += 1;
                }
                if let (Some(o), Some(gm)) = (obs_kt, gfs_kt) {
                    c.gb_sum += o - gm;
                    c.gb_n += 1;
                }
            };

            update_craft(h.crafts.entry(craft_id.clone()).or_default());
            update_craft(z.crafts.entry(craft_id).or_default());
        }

        let mut hourly_7d: Vec<HourlyErrorBucket> = Vec::with_capacity(hourly_map.len());
        for (bts, h) in hourly_map {
            if h.n_obs == 0 {
                continue;
            }
            let e_vals: Vec<f64> = h
                .crafts
                .values()
                .filter(|c| c.e_n > 0)
                .map(|c| c.e_sum / c.e_n as f64)
                .collect();
            let g_vals: Vec<f64> = h
                .crafts
                .values()
                .filter(|c| c.g_n > 0)
                .map(|c| c.g_sum / c.g_n as f64)
                .collect();
            let eb_vals: Vec<f64> = h
                .crafts
                .values()
                .filter(|c| c.eb_n > 0)
                .map(|c| c.eb_sum / c.eb_n as f64)
                .collect();
            let gb_vals: Vec<f64> = h
                .crafts
                .values()
                .filter(|c| c.gb_n > 0)
                .map(|c| c.gb_sum / c.gb_n as f64)
                .collect();

            let es = compute_sample_stats(&e_vals);
            let gs = compute_sample_stats(&g_vals);
            let e_bias = if eb_vals.is_empty() {
                None
            } else {
                Some(round1(eb_vals.iter().sum::<f64>() / eb_vals.len() as f64))
            };
            let g_bias = if gb_vals.is_empty() {
                None
            } else {
                Some(round1(gb_vals.iter().sum::<f64>() / gb_vals.len() as f64))
            };

            hourly_7d.push(HourlyErrorBucket {
                ts: bts,
                iso: iso_from_ts(bts),
                n_obs: h.n_obs,
                unique_crafts: h.crafts.len(),
                outliers_excluded: h.outliers,
                ecmwf_mae_kt: es.mae,
                ecmwf_rmse_kt: es.rmse,
                ecmwf_ci95_kt: es.ci95,
                gfs_mae_kt: gs.mae,
                gfs_rmse_kt: gs.rmse,
                gfs_ci95_kt: gs.ci95,
                ecmwf_bias_kt: e_bias,
                gfs_bias_kt: g_bias,
                high_err_pct: round1((h.high_cnt as f64 / h.n_obs as f64) * 100.0),
            });
        }

        // Last 24h 5-minute benchmark ticks
        let mut stmt_tk = self.conn.prepare(
            r#"
            SELECT
                ts, iso, active_balloons, global_sondes_24h, global_rx_24h,
                samples, ecmwf_mae_kt, gfs_mae_kt, high_error_gt15kt, ingest_ms
            FROM benchmark_ticks
            WHERE ts >= ?1
            ORDER BY ts ASC
            "#,
        )?;
        let ticks_24h = stmt_tk
            .query_map(params![cutoff_24h], |row| {
                Ok(BenchmarkTickPoint {
                    ts: row.get(0)?,
                    iso: row.get(1)?,
                    active_balloons: row.get::<_, i64>(2)? as usize,
                    global_sondes_24h: row.get::<_, i64>(3)? as usize,
                    global_rx_24h: row.get::<_, i64>(4)? as usize,
                    samples: row.get::<_, i64>(5)? as usize,
                    ecmwf_mae_kt: row.get::<_, Option<f64>>(6)?.map(round1),
                    gfs_mae_kt: row.get::<_, Option<f64>>(7)?.map(round1),
                    high_error_gt15kt: row.get::<_, i64>(8)? as usize,
                    ingest_ms: row.get::<_, i64>(9)? as u64,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        // Per-corridor independent per-craft verification leaderboard
        let mut corridors_7d: Vec<CorridorErrorSummary> = Vec::new();
        for (zone, z) in zone_map {
            if z.n_obs < 2 {
                continue;
            }
            let e_vals: Vec<f64> = z
                .crafts
                .values()
                .filter(|c| c.e_n > 0)
                .map(|c| c.e_sum / c.e_n as f64)
                .collect();
            let g_vals: Vec<f64> = z
                .crafts
                .values()
                .filter(|c| c.g_n > 0)
                .map(|c| c.g_sum / c.g_n as f64)
                .collect();
            let es = compute_sample_stats(&e_vals);
            let gs = compute_sample_stats(&g_vals);
            let n_crafts = z.crafts.len();
            let better = compare_models_significance(es.mae, es.ci95, gs.mae, gs.ci95, n_crafts);

            corridors_7d.push(CorridorErrorSummary {
                zone,
                sparse: z.sparse,
                n_obs: z.n_obs,
                crafts: n_crafts,
                outliers_excluded: z.outliers,
                ecmwf_mae_kt: es.mae,
                ecmwf_ci95_kt: es.ci95,
                gfs_mae_kt: gs.mae,
                gfs_ci95_kt: gs.ci95,
                better_model: better,
                max_err_kt: Some(round1(z.max_err)),
            });
        }
        corridors_7d.sort_by(|a, b| {
            b.ecmwf_mae_kt
                .unwrap_or(0.0)
                .partial_cmp(&a.ecmwf_mae_kt.unwrap_or(0.0))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        corridors_7d.truncate(16);

        let actual_span_hours = archive.actual_span_hours;
        let actual_span_days = round2(actual_span_hours / 24.0);
        let span_label = archive.span_label.clone();

        // Keep HashSet import used if needed or suppress
        let _ = HashSet::<String>::new();

        Ok(TimeSeriesSnapshot {
            schema_version: 2,
            generated_utc: generated_utc.to_string(),
            actual_span_hours,
            actual_span_days,
            span_label,
            outliers_excluded_total,
            methodology_revision_note: Some(METHODOLOGY_REVISION_NOTE.to_string()),
            archive,
            hourly_7d,
            ticks_24h,
            corridors_7d,
        })
    }

    /// Export verified observations from the last `days` days into a standalone CSV file.
    pub fn export_csv(&self, out_path: &Path, days: i64) -> Result<usize, ArchiveError> {
        let cutoff = Utc::now().timestamp() - days * 86_400;
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut w = BufWriter::new(fs::File::create(out_path)?);
        writeln!(
            w,
            "craft_id,kind,callsign,source,alt_source,ts,iso,lat,lon,alt_m,pressure_hpa,temp_c,obs_kt,obs_deg,ecmwf_kt,ecmwf_deg,gfs_kt,gfs_deg,err_ecmwf_kt,err_gfs_kt,zone,sparse"
        )?;

        let mut stmt = self.conn.prepare(
            r#"
            SELECT
                craft_id, kind, callsign, source, alt_source, ts, iso,
                lat, lon, alt_m, pressure_hpa, temp_c, obs_kt, obs_deg,
                ecmwf_kt, ecmwf_deg, gfs_kt, gfs_deg, err_ecmwf_kt, err_gfs_kt, zone, sparse
            FROM obs_verified
            WHERE ts >= ?1
            ORDER BY ts ASC
            "#,
        )?;

        let mut count = 0usize;
        let rows = stmt.query_map(params![cutoff], |r| {
            let opt = |idx: usize| -> rusqlite::Result<String> {
                Ok(r.get::<_, Option<f64>>(idx)?
                    .map(|v| format!("{:.2}", v))
                    .unwrap_or_default())
            };
            let zone: String = r.get(20)?;
            Ok(format!(
                "{},{},{},{},{},{},{},{:.4},{:.4},{:.1},{:.1},{},{},{},{},{},{},{},{},{},\"{}\",{}",
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, f64>(7)?,
                r.get::<_, f64>(8)?,
                r.get::<_, f64>(9)?,
                r.get::<_, f64>(10)?,
                opt(11)?,
                opt(12)?,
                opt(13)?,
                opt(14)?,
                opt(15)?,
                opt(16)?,
                opt(17)?,
                opt(18)?,
                opt(19)?,
                zone.replace('"', "'"),
                r.get::<_, i64>(21)?,
            ))
        })?;

        for line in rows {
            writeln!(w, "{}", line?)?;
            count += 1;
        }
        w.flush()?;
        Ok(count)
    }
}

fn iso_from_ts(ts: i64) -> String {
    DateTime::<Utc>::from_timestamp(ts, 0)
        .unwrap_or_else(Utc::now)
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn day_from_ts(ts: i64) -> String {
    DateTime::<Utc>::from_timestamp(ts, 0)
        .unwrap_or_else(Utc::now)
        .format("%Y-%m-%d")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MissionCounts, ModelComparison, ModelScoreboard};

    fn sample_float() -> (BalloonSummary, Vec<TrackPoint>) {
        let base_ts = 1_797_940_000;
        let pts = vec![
            TrackPoint {
                ts: base_ts,
                iso: iso_from_ts(base_ts),
                lat: 40.5,
                lon: -130.2,
                alt_m: 14_500.0,
                temp_c: Some(-42.0),
                obs_kt: Some(60.0),
                obs_deg: Some(100.0),
                obs_uncertainty_kt: Some(1.5),
                obs_baseline_min: Some(120.0),
                obs_from_ts: None,
                obs_from_lat: None,
                obs_from_lon: None,
                pos_precision_km: Some(3.2),
                ecmwf_kt: Some(52.0),
                ecmwf_deg: Some(98.0),
                gfs_kt: Some(50.0),
                gfs_deg: Some(95.0),
                err_ecmwf_kt: Some(8.2),
                err_gfs_kt: Some(10.6),
                rx_count: Some(5),
                snr: Some(-24.0),
            },
            TrackPoint {
                ts: base_ts + 3600,
                iso: iso_from_ts(base_ts + 3600),
                lat: 40.6,
                lon: -129.0,
                alt_m: 14_600.0,
                temp_c: Some(-41.0),
                obs_kt: Some(72.0),
                obs_deg: Some(102.0),
                obs_uncertainty_kt: Some(1.5),
                obs_baseline_min: Some(120.0),
                obs_from_ts: None,
                obs_from_lat: None,
                obs_from_lon: None,
                pos_precision_km: Some(3.2),
                ecmwf_kt: Some(54.0),
                ecmwf_deg: Some(98.0),
                gfs_kt: Some(56.0),
                gfs_deg: Some(99.0),
                err_ecmwf_kt: Some(18.4),
                err_gfs_kt: Some(16.2),
                rx_count: Some(6),
                snr: Some(-22.0),
            },
        ];
        let summary = BalloonSummary {
            id: "TEST-1".into(),
            slug: "TEST-1".into(),
            callsign: "TEST-1".into(),
            source: "sondehub".into(),
            modulation: "WSPR".into(),
            alt_source: "telemetry".into(),
            hardware_type: Some("Jetpack".into()),
            software_name: None,
            detail: None,
            comment: None,
            locator: "CN40wu".into(),
            lat: 40.6,
            lon: -129.0,
            alt_m: 14_600.0,
            pressure_hpa: 130.0,
            temp_c: Some(-41.0),
            batt_v: None,
            sats: None,
            power_dbm: None,
            obs_kt: Some(72.0),
            obs_deg: Some(102.0),
            obs_uncertainty_kt: Some(1.5),
            obs_baseline_min: Some(120.0),
            days_aloft: Some(12),
            est_laps: Some(0.4),
            launch_date: None,
            dist_24h_km: 1200.0,
            fix_count: 2,
            rx_count: 6,
            max_rx_km: Some(3200.0),
            snr: Some(-22.0),
            frequency_mhz: Some(14.097),
            uploaders: vec![],
            top_rx_links: vec![],
            last_seen_ts: base_ts + 3600,
            last_seen_iso: iso_from_ts(base_ts + 3600),
            age_min: 1,
            activity_status: "live_1h".into(),
            zone: "Pacific Ocean".into(),
            sparse_corridor: true,
            missions: vec!["stratospheric_float".into()],
            models: ModelComparison::default(),
            track_file: "data/tracks/TEST-1.json".into(),
            trail: vec![[-130.2, 40.5], [-129.0, 40.6]],
        };
        (summary, pts)
    }

    #[test]
    fn deduplicates_observations_and_rolls_up_hourly_and_corridors() {
        let dir = std::env::temp_dir().join(format!("ambar_ts_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        let mut arch = TimeSeriesArchive::open(&dir).expect("open archive");
        let (summary, pts) = sample_float();
        let now_ts = pts[1].ts + 120;
        let stats = FleetStats {
            active_balloons: 1,
            active_1h_balloons: 1,
            active_6h_balloons: 1,
            balloons_24h: 1,
            sondehub_balloons: 1,
            wspr_only_balloons: 0,
            global_sondes_24h: 0,
            airborne_soundings: 0,
            finished_soundings: 0,
            global_wspr_rx_24h: 10,
            wspr_spots_24h: 1000,
            missions: MissionCounts {
                all_nodes: 11,
                circumnavigators: 0,
                stratospheric_floats: 1,
                model_divergence: 1,
                data_sparse: 1,
                active_soundings: 0,
                airborne_soundings: 0,
                finished_soundings: 0,
                rx_mesh: 10,
            },
            scoreboard: ModelScoreboard {
                samples: 1,
                unique_crafts: 1,
                outliers_excluded: 0,
                ecmwf_mae_kt: Some(18.4),
                ecmwf_rmse_kt: Some(18.4),
                gfs_mae_kt: Some(16.2),
                gfs_rmse_kt: Some(16.2),
                high_error_gt15kt: 1,
                ..Default::default()
            },
        };

        let r1 = arch
            .record_ingest(
                now_ts,
                &iso_from_ts(now_ts),
                &[FloatArchiveInput {
                    summary: &summary,
                    points: &pts,
                }],
                &[],
                &stats,
                None,
                500,
                Some(42_000),
            )
            .expect("first ingest");
        assert_eq!(r1.new_float_obs, 2);
        assert_eq!(r1.rejected_jumps, 0);
        assert_eq!(r1.stats.total_obs, 2);

        // Re-ingesting identical track points must insert ZERO duplicates in SQLite or NDJSON!
        let r2 = arch
            .record_ingest(
                now_ts + 300,
                &iso_from_ts(now_ts + 300),
                &[FloatArchiveInput {
                    summary: &summary,
                    points: &pts,
                }],
                &[],
                &stats,
                None,
                480,
                Some(42_100),
            )
            .expect("second ingest");
        assert_eq!(r2.new_float_obs, 0);
        assert_eq!(r2.stats.total_obs, 2);
        assert_eq!(r2.stats.benchmark_ticks, 2);

        let snap = arch
            .export_timeseries(now_ts + 300, &iso_from_ts(now_ts + 300))
            .expect("export timeseries");
        assert_eq!(snap.hourly_7d.len(), 2);
        assert_eq!(snap.ticks_24h.len(), 2);
        assert_eq!(snap.corridors_7d.len(), 1);
        assert_eq!(snap.corridors_7d[0].n_obs, 2);
        assert_eq!(snap.corridors_7d[0].crafts, 1);
        assert_eq!(snap.corridors_7d[0].ecmwf_mae_kt, Some(13.3));
        assert_eq!(snap.corridors_7d[0].better_model, "insufficient_data");
        assert!(snap.span_label.contains("1.0h"));

        // Verify >250 kt jump is rejected!
        let mut jump_pt = pts[1].clone();
        jump_pt.ts = pts[1].ts + 600; // 10 min later
        jump_pt.iso = iso_from_ts(jump_pt.ts);
        jump_pt.lat = 35.0;
        jump_pt.lon = 140.0; // teleport across Pacific!
        let r3 = arch
            .record_ingest(
                now_ts + 600,
                &iso_from_ts(now_ts + 600),
                &[FloatArchiveInput {
                    summary: &summary,
                    points: &[jump_pt],
                }],
                &[],
                &stats,
                None,
                480,
                Some(42_100),
            )
            .expect("jump ingest");
        assert_eq!(r3.new_float_obs, 0);
        assert_eq!(r3.rejected_jumps, 1);

        let _ = fs::remove_dir_all(&dir);
    }
}
