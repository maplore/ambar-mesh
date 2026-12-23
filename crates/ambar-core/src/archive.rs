use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection};
use serde::Serialize;
use thiserror::Error;

use crate::geo::{isa_pressure_hpa, planetary_zone, round1};
use crate::model::{
    ArchiveStats, BalloonSummary, BenchmarkTickPoint, CorridorErrorSummary, FleetStats,
    HourlyErrorBucket, JetGrid, SondeSummary, TimeSeriesSnapshot, TrackPoint,
};

#[derive(Debug, Error)]
pub enum ArchiveError {
    #[error("sqlite error: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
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
        let mut ndjson_by_day: HashMap<String, Vec<String>> = HashMap::new();

        {
            let tx = self.conn.transaction()?;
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

            // 1. Archive every point on every active solar float track (deduplicated permanently!)
            for f in floats {
                let s = f.summary;
                for pt in f.points {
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

            // 2. Archive verified upper-air radiosonde fixes (8–15.5 km wind_alt_m & non-burst)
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
                let pressure_hpa = s
                    .models
                    .ecmwf
                    .as_ref()
                    .map(|m| m.pressure_hpa)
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
                    s.lat,
                    s.lon,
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
                    s.zone,
                    if s.sparse_corridor { 1i32 } else { 0i32 },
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
                        lat: s.lat,
                        lon: s.lon,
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
                        zone: &s.zone,
                        sparse: s.sparse_corridor,
                    })?;
                    ndjson_by_day.entry(day_key).or_default().push(line);
                }
            }
            drop(stmt);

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

            // 4. Archive each distinct 6-hourly 250 hPa ECMWF wind cube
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

        // Flush only newly-inserted deduplicated rows to daily NDJSON archive files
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
            "SELECT COUNT(*) FROM obs_verified WHERE alt_source IN ('telemetry', 'sonde_wind') AND COALESCE(err_ecmwf_kt, 0) <= 85.0 AND COALESCE(err_gfs_kt, 0) <= 85.0 AND (err_ecmwf_kt IS NOT NULL OR err_gfs_kt IS NOT NULL)",
            [],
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
        let (first_obs_iso, latest_obs_iso): (Option<String>, Option<String>) = self
            .conn
            .query_row("SELECT MIN(iso), MAX(iso) FROM obs_verified", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;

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
            unique_crafts,
            benchmark_ticks,
            jet_snapshots,
            daily_files,
            first_obs_iso,
            latest_obs_iso,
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

        // 1. Hourly aggregated ECMWF vs GFS error history over last 7 days (telemetry floats + verified sondes)
        let mut stmt_hr = self.conn.prepare(
            r#"
            SELECT
                (ts / 3600) * 3600 AS bucket_ts,
                COUNT(*) AS n_obs,
                AVG(err_ecmwf_kt) AS ecmwf_mae,
                AVG(err_gfs_kt) AS gfs_mae,
                AVG(CASE WHEN obs_kt IS NOT NULL AND ecmwf_kt IS NOT NULL THEN obs_kt - ecmwf_kt END) AS ecmwf_bias,
                AVG(CASE WHEN obs_kt IS NOT NULL AND gfs_kt IS NOT NULL THEN obs_kt - gfs_kt END) AS gfs_bias,
                SUM(CASE WHEN COALESCE(err_ecmwf_kt, 0) >= 15.0 OR COALESCE(err_gfs_kt, 0) >= 15.0 THEN 1 ELSE 0 END) AS high_cnt
            FROM obs_verified
            WHERE ts >= ?1
              AND alt_source IN ('telemetry', 'sonde_wind') AND COALESCE(err_ecmwf_kt, 0) <= 85.0 AND COALESCE(err_gfs_kt, 0) <= 85.0
              AND (err_ecmwf_kt IS NOT NULL OR err_gfs_kt IS NOT NULL)
            GROUP BY bucket_ts
            ORDER BY bucket_ts ASC
            "#,
        )?;
        let hourly_7d = stmt_hr
            .query_map(params![cutoff_7d], |row| {
                let bts: i64 = row.get(0)?;
                let n_obs: i64 = row.get(1)?;
                let e_mae: Option<f64> = row.get(2)?;
                let g_mae: Option<f64> = row.get(3)?;
                let e_bias: Option<f64> = row.get(4)?;
                let g_bias: Option<f64> = row.get(5)?;
                let high_cnt: i64 = row.get(6)?;
                Ok(HourlyErrorBucket {
                    ts: bts,
                    iso: iso_from_ts(bts),
                    n_obs: n_obs as usize,
                    ecmwf_mae_kt: e_mae.map(round1),
                    gfs_mae_kt: g_mae.map(round1),
                    ecmwf_bias_kt: e_bias.map(round1),
                    gfs_bias_kt: g_bias.map(round1),
                    high_err_pct: if n_obs > 0 {
                        round1((high_cnt as f64 / n_obs as f64) * 100.0)
                    } else {
                        0.0
                    },
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        // 2. Last 24h 5-minute benchmark ticks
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

        // 3. Per-corridor 7-day forecast verification summary
        let mut stmt_cor = self.conn.prepare(
            r#"
            SELECT
                zone,
                MAX(sparse) AS is_sparse,
                COUNT(*) AS n_obs,
                COUNT(DISTINCT craft_id) AS crafts,
                AVG(err_ecmwf_kt) AS ecmwf_mae,
                AVG(err_gfs_kt) AS gfs_mae,
                MAX(COALESCE(err_ecmwf_kt, err_gfs_kt, 0.0)) AS max_err
            FROM obs_verified
            WHERE ts >= ?1
              AND alt_source IN ('telemetry', 'sonde_wind') AND COALESCE(err_ecmwf_kt, 0) <= 85.0 AND COALESCE(err_gfs_kt, 0) <= 85.0
              AND (err_ecmwf_kt IS NOT NULL OR err_gfs_kt IS NOT NULL)
            GROUP BY zone
            HAVING n_obs >= 2
            ORDER BY ecmwf_mae DESC
            LIMIT 12
            "#,
        )?;
        let corridors_7d = stmt_cor
            .query_map(params![cutoff_7d], |row| {
                Ok(CorridorErrorSummary {
                    zone: row.get(0)?,
                    sparse: row.get::<_, i64>(1)? != 0,
                    n_obs: row.get::<_, i64>(2)? as usize,
                    crafts: row.get::<_, i64>(3)? as usize,
                    ecmwf_mae_kt: row.get::<_, Option<f64>>(4)?.map(round1),
                    gfs_mae_kt: row.get::<_, Option<f64>>(5)?.map(round1),
                    max_err_kt: row.get::<_, Option<f64>>(6)?.map(round1),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(TimeSeriesSnapshot {
            schema_version: 1,
            generated_utc: generated_utc.to_string(),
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
            last_seen_ts: base_ts + 3600,
            last_seen_iso: iso_from_ts(base_ts + 3600),
            age_min: 1,
            zone: "Pacific Ocean Corridor".into(),
            sparse_corridor: true,
            missions: vec!["circumnavigator".into()],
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
            sondehub_balloons: 1,
            wspr_only_balloons: 0,
            global_sondes_24h: 0,
            global_wspr_rx_24h: 10,
            wspr_spots_24h: 1000,
            missions: MissionCounts {
                all_nodes: 11,
                circumnavigators: 1,
                model_divergence: 1,
                data_sparse: 1,
                active_soundings: 0,
                rx_mesh: 10,
            },
            scoreboard: ModelScoreboard {
                samples: 1,
                ecmwf_mae_kt: Some(18.4),
                ecmwf_rmse_kt: Some(18.4),
                gfs_mae_kt: Some(16.2),
                gfs_rmse_kt: Some(16.2),
                high_error_gt15kt: 1,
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
        assert_eq!(snap.corridors_7d[0].ecmwf_mae_kt, Some(13.3));

        // Verify NDJSON file has exactly 2 non-duplicated lines
        let day_file = dir
            .join("daily")
            .join(format!("obs-{}.ndjson", day_from_ts(pts[0].ts)));
        let nd_lines = fs::read_to_string(day_file)
            .expect("read ndjson")
            .lines()
            .count();
        assert_eq!(nd_lines, 2);

        let _ = fs::remove_dir_all(&dir);
    }
}
