# Ambar Mesh — Scientific & Verification Methodology

This document describes the exact atmospheric calculations, radio-telemetry quality filters, wind-model comparison metrics, and archival guarantees implemented in `crates/ambar-core`.

---

## 1. Live Telemetry Ingestion

Every 5 minutes, `ambar-ingest run` pulls three open feeds in parallel:

1. **WSPR Live (`db1.wspr.live` ClickHouse JSON):**
   - Queries active amateur pico-balloon callsigns, Type 1/2/3 encoded telemetry slots, and global wideband SDR reception spots over a rolling 24-hour window (`~6.4M` spots/day).
   - Aggregates volunteer ground receiver nodes (`rx_stations.json`) with per-band decode counts (`40m`, `30m`, `20m`, `17m`, `15m`, `10m`) and maximum skywave propagation distance.
2. **SondeHub Amateur & Radiosondes (`api.v2.sondehub.org`):**
   - Fetches active amateur high-altitude float telemetry (APRS, Horus Binary, LoRa, WSPR bridges) and operational synoptic weather radiosondes (Vaisala RS41, Meteomodem M20, iMet-4, Meisei, Changwang).
   - Retains vertical ascent/descent profiles (altitude, temperature, humidity, wind vector, pressure, SNR, battery voltage).
3. **Native 0.25° Operational NWP GRIB2 Grids (`crates/ambar-core/src/native_grib.rs`):**
   - Directly downloads 6-hourly **ECMWF IFS 0.25° Open Data** (`oper`, CC BY 4.0, `data.ecmwf.int/forecasts`) and **NOAA GFS 0.25°** (Public Domain) GRIB2 byte-ranges for `u`, `v`, temperature `t`, and geopotential height `gh`/`HGT` across five standard pressure levels (`300`, `250`, `200`, `150`, `100 hPa`), storing compact `AMBGRID2` grids for sub-millisecond bilinear evaluation.
   - The coarse 12° global `jet_250.json` grid is used solely for WebGL globe ribbon animation and explicitly labelled `"12° visual grid"` — never for scoring or point lookups.

---

## 2. Barometric Altitude & Vertical Interpolation

Each observed craft reports geometric/GPS altitude `z` (meters) or barometric pressure. When native 0.25° geopotential height grids (`gh`/`HGT`) are present, `ambar-core` matches `z` directly against local model geopotential height at the craft's exact `(lat, lon, t)` before log-pressure interpolation — eliminating 500–1,200 m tropical/subtropical ISA height mismatches. When pressure fallback is needed, `ambar-core::geo` applies the **International Standard Atmosphere (ISA)**:

- **Troposphere (`z ≤ 11,000 m`):**
  `P(z) = 1013.25 · (1 - 0.0065 · z / 288.15)^5.25588` hPa
- **Lower Stratosphere (`11,000 m < z ≤ 20,000 m`, isothermal `216.65 K`):**
  `P(z) = 226.321 · exp(-0.000157688 · (z - 11000))` hPa
- **Mid Stratosphere (`z > 20,000 m`):**
  Lapse-rate continuation clamped cleanly into the `300–100 hPa` verification band for jet-level model comparison.

Between bracketing pressure levels `(P_lo, P_hi)`, model wind vectors `(u, v)` are linearly interpolated in **`ln(P)`** (log-pressure space), which matches hydrostatic vertical coordinates in operational NWP models.

---

## 3. Drift-Velocity Hygiene & Verification Rules

Raw amateur radio telemetry contains quantization noise that can easily fabricate fake forecast errors if not filtered strictly. Ambar enforces four hard hygiene gates:

1. **Minimum Baseline for Grid-Quantized Drift:**
   A 6-character Maidenhead locator covers roughly `4.6 km × 9.3 km` at mid-latitudes. Taking short two-point finite differences produces substantial grid-step sawtooth jitter. Starting in v0.3.0, `ambar-core` fits observed balloon ground drift velocity `(obs_kt, obs_deg)` using a **90–180 minute local tangent-plane ordinary least-squares (OLS)** regression with explicit per-fix uncertainty (`obs_uncertainty_kt`), compared against Simpson path-averaged native `0.25°` model winds along the same flight segment. A hard `<= 250 kt` kinematic jump guard rejects corrupted positions and shared-callsign teleports.
2. **Coarse 4-Character Track Exclusion:**
   Floats reporting only 4-character Maidenhead grids (`~110 km × 220 km`) or lacking verified altitude telemetry are tagged `alt_source = "estimated_float"` and **excluded from headline MAE/RMSE error scoreboards and corridor rankings**.
3. **Strict Headline Verification Filter:**
   Headline verification metrics and time-series rollups (`timeseries.json`) aggregate by **independent craft** (reporting `n_crafts` and 95% confidence intervals so correlated fixes from one balloon never dominate the average), validate continuously against Vaisala RS41 radiosondes evaluated at their exact `8.0–15.5 km` wind-fix coordinates `(wind_lat, wind_lon, wind_alt_m, wind_ts)`, and include only observations where:
   - `alt_source IN ('telemetry', 'sonde_wind')`, and
   - `err_ecmwf_kt <= 85.0` and `err_gfs_kt <= 85.0` (with every excluded outlier explicitly counted in `outliers_excluded`).
   - Model comparisons report `better_model = "inconclusive"` unless the gap exceeds the combined uncertainty.
4. **Vector Wind Error Definition:**
   Errors are computed in **full 2D vector space** (capturing both speed and direction mismatches), not scalar speed difference alone:
   - `err_kt = hypot(u_obs - u_model, v_obs - v_model)`
   - **MAE:** arithmetic mean of `err_kt` across verified samples
   - **RMSE:** `sqrt(mean(err_kt^2))`
   - **High-divergence threshold:** `err_kt > 15.0 kt` (triggers the `Drift Δ` lens and visual alert ring on the globe).

---

## 4. Antimeridian-Safe 48-Hour RK2 Advection

For active floats, `ambar-core::advect` integrates a 48-hour forward trajectory on the spherical Earth using a **2nd-order Runge-Kutta (midpoint RK2)** scheme against the gridded `250 hPa` wind field:
- Hourly step size (`Δt = 3600 s`), converting `(u, v)` m/s to `Δlat` and `Δlon = u·Δt / (R_earth · cos(lat))` with polar-latitude clamps.
- Longitudes wrap cleanly across `±180°` (the Pacific antimeridian) and are segmented before rendering so tracks never draw horizontal artifacts across the globe.

---

## 5. Append-Only Time-Series Archive

To prevent live telemetry from evaporating between polls, `ambar-core::archive` maintains an embedded **SQLite WAL** database (`ambar_ts.sqlite3`) alongside append-only daily NDJSON logs (`daily/obs-YYYY-MM-DD.ndjson`):
- `obs_verified` uses `PRIMARY KEY (craft_id, ts)` with `INSERT OR IGNORE` so duplicate polls are idempotent and only newly observed fixes are appended to daily NDJSON files.
- `benchmark_ticks` logs fleet counts, MAE/RMSE, peak jet speed, ingest latency, and RSS every 5 minutes.
- `jet_snapshots` archives global `250 hPa` wind cubes keyed by `valid_utc` (every 6 hours).
- On every run, the engine rolls up the latest 7-day hourly verification curves (`hourly_7d`), 24-hour operational ticks (`ticks_24h`), and 12 regional corridor MAE rankings (`corridors_7d`) into `timeseries.json`.

---

## 6. Honest Scientific Caveats

- **Volunteer Reception Geometry:** SondeHub and WSPR Live reflect volunteer SDR receiver coverage rather than every private WMO GTS sounding. An empty patch on the map indicates lack of open volunteer reception as well as potential synoptic gaps.
- **Unshielded Board Temperatures:** Solar pico trackers typically report PCB/MCU temperature warmed by direct solar radiation in thin stratospheric air rather than aspirated ambient air temperature. Radiosondes (e.g., Vaisala RS41) use calibrated external boom thermistors and remain the reference for ambient temperature profiles.
- **ISA Pressure Approximation:** Converting GPS altitude via ISA introduces minor vertical offset (`±5–15 hPa`) near deep cyclones or strong tropopause folds compared to geopotential height surfaces.
