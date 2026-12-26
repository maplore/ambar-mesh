# Ambar Mesh — Public Data & Archive Schemas

All live JSON files are written atomically (temporary file + rename) by `ambar-ingest run` into `--out-dir` and served at `https://ambarmesh.com/data/`.

---

## 1. Live Static JSON Endpoints (`CC BY 4.0`)

### `GET /data/status.json`
Health, latency, ingest counters, live scoreboard, and archive totals. Polled every 60 seconds by the frontend freshness watchdog.

| Field | Type | Description |
| :--- | :--- | :--- |
| `generated_utc` | ISO-8601 string | UTC timestamp of the last completed Rust ingest run |
| `ingest_ms` | integer | End-to-end cycle wall time in milliseconds |
| `rss_kb` | integer | Process peak resident memory in KiB |
| `wspr_spots_24h` | integer | Total global WSPR spots queried in the 24h window |
| `scoreboard` | object | `{ samples, ecmwf_mae_kt, ecmwf_rmse_kt, gfs_mae_kt, gfs_rmse_kt, high_error_gt15kt }` |
| `archive` | object | `{ db_bytes, total_obs, float_obs, sonde_obs, verified_err_obs, unique_crafts, benchmark_ticks, jet_snapshots, daily_files, first_obs_iso, latest_obs_iso }` |
| `warnings` | string[] | Empty array when all upstream feeds succeeded cleanly |

### `GET /data/fleet.json`
Active global solar pico balloons and 24-hour operational weather radiosondes.

- Top-level keys: `schema_version`, `generated_utc`, `stats`, `balloons[]`, `sondes[]`.
- **`balloons[]`** key fields: `id`, `slug`, `callsign`, `source`, `modulation`, `alt_source` (`telemetry` or `estimated_float`), `hardware_type`, `locator`, `lat`, `lon`, `alt_m`, `pressure_hpa`, `temp_c`, `batt_v`, `obs_kt`, `obs_deg`, `dist_24h_km`, `rx_count`, `max_rx_km`, `zone`, `sparse_corridor`, `missions[]`, `models` (`ecmwf` & `gfs` interpolated vectors + `err_kt`), `track_file`, `trail[]`.
- **`sondes[]`** key fields: `id`, `serial`, `manufacturer`, `sonde_type`, `phase`, `lat`, `lon`, `alt_m`, `max_alt_m`, `vel_v_ms`, `temp_c`, `humidity_pct`, `pressure_hpa`, `obs_kt`, `obs_deg`, `wind_alt_m`, `frequency_mhz`, `snr`, `uploader`, `zone`, `sparse_corridor`, `models`, `profile[]`.

### `GET /data/rx_stations.json`
JSON array of active wideband HF SDR listeners receiving WSPR signals worldwide:
`id`, `callsign`, `loc`, `lat`, `lon`, `spots_24h`, `uniq_tx_24h`, `max_dist_km`, `bands`, `receiver_sw`, `last_seen_iso`, `zone`, `sparse_corridor`.

### `GET /data/disagreement.json`
Global 250 hPa `|ECMWF - GFS|` divergence snapshot generated from native `0.25°` GRIB2 grids:
- `global_stats`: `cos(lat)`-weighted `mean_diff_kt`, `p95_diff_kt`, `max_diff_kt`, `pct_area_gt_15kt`, `pct_area_gt_25kt`.
- `hotspots[]`: top 12 distinct weather-system disagreement centers (`>= 900 km` NMS).
- `tie_breakers[]`: live physical balloons & RS41 radiosondes inside high-disagreement zones showing `winner` (`ecmwf`, `gfs`, or `unresolved`).
- `grid_12deg`: explicitly labelled 12° visual animation grid.

### `GET /data/blindspots.json`
India & Monsoon 7-sector (`india_subregions[]`) and 14 global region (`global_regions[]`) open-reception coverage analysis with `rx_count`, `sondes_24h`, `nearest_rx_km`, `severity` (`critical`, `severe`, `moderate`, `well_covered`), and volunteer deployment guidance.

### Versioned REST API (`GET /api/v1/openapi.json`)
All live snapshots, native `0.25°` vertical column / CAT shear diagnostics (`/api/v1/sky-above`), model disagreement (`/api/v1/disagreement`), blind-spots (`/api/v1/blindspots`), and citable scorecards (`/api/v1/scorecard`) are also served over a unified OpenAPI 3.1 REST API sharing the exact same Rust core as `/mcp`.

### `GET /data/jet_250.json`
Global `250 hPa` (`~10.4 km`) ECMWF IFS wind cube powering the live jet-stream ribbons and RK2 advection:
`generated_utc`, `valid_utc`, `model`, `level_hpa`, `lat0`, `lon0`, `dlat`, `dlon`, `ny`, `nx`, `speed_kt_max`, `u[]`, `v[]`.

### `GET /data/timeseries.json`
Rolling historical rollups emitted directly from the embedded SQLite WAL archive:
- `archive`: cumulative archive metadata and coverage range (`first_obs_iso` → `latest_obs_iso`).
- `hourly_7d[]`: `{ ts, iso, n_obs, ecmwf_mae_kt, gfs_mae_kt, ecmwf_bias_kt, gfs_bias_kt, high_err_pct }`.
- `ticks_24h[]`: 5-minute ingest ticks `{ ts, iso, active_balloons, global_sondes_24h, global_rx_24h, samples, ecmwf_mae_kt, gfs_mae_kt, high_error_gt15kt, ingest_ms }`.
- `corridors_7d[]`: 12 global regional corridors `{ zone, sparse, n_obs, crafts, ecmwf_mae_kt, gfs_mae_kt, max_err_kt }`.

---

## 2. Embedded SQLite WAL Schema (`ambar_ts.sqlite3`)

Managed automatically by `crates/ambar-core/src/archive.rs` in `journal_mode=WAL`:

```sql
CREATE TABLE obs_verified (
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

CREATE TABLE benchmark_ticks (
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

CREATE TABLE jet_snapshots (
    valid_utc     TEXT PRIMARY KEY,
    captured_ts   INTEGER NOT NULL,
    model         TEXT NOT NULL,
    level_hpa     INTEGER NOT NULL,
    speed_kt_max  REAL NOT NULL,
    payload_json  TEXT NOT NULL
);
```

Exporting a rolling window to CSV:

```bash
ambar-ingest export-csv --archive-dir ./archive --out verified.csv --days 30
```
