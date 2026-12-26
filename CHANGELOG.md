# Changelog

All notable changes to **Ambar Mesh** are documented in this file.
This project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.4.0] - 2026-12-26

### Added
- **Client-Neutral Versioned OpenAPI 3.1 REST API (`/api/v1/*`):** Shares the exact same compiled Rust core and snapshot cache as the MCP server so any AI assistant, script, or web client receives byte-consistent answers across 11 documented endpoints (`/api/v1/openapi.json`, `/api/v1/status`, `/api/v1/sky-above`, `/api/v1/disagreement`, `/api/v1/blindspots`, `/api/v1/scorecard`, `/api/v1/balloons`, `/api/v1/balloons/{id}`, `/api/v1/sondes`, `/api/v1/jet`, `/api/v1/verification`, `/api/v1/listeners`).
- **Live ECMWF vs. GFS Model Disagreement & Physical Tie-Breakers (`get_model_disagreement`, `/api/v1/disagreement`, `disagreement.json`):** Global `cos(lat)`-weighted 250 hPa `|ECMWF - GFS|` statistics, top 12 spatially separated weather-system hotspots (`>= 900 km` NMS), 12° visual grid, and live physical balloon/RS41 tie-breakers showing which forecast model won where the two models diverged.
- **"What Is Above Me Right Now?" Vertical Atmospheric Column (`get_sky_above`, `/api/v1/sky-above`):** Native `0.25°` 5-level (`300-100 hPa` / FL300-FL530) ECMWF & GFS wind, temperature, and geopotential profile, vertical wind shear (`kt/1,000 ft` and `s^-1`), Brunt-Väisälä `N^2` & gradient Richardson number `Ri` clear-air turbulence (CAT) proxy with mandatory **NOT FOR NAVIGATION** disclaimer, nearby airborne floats/sondes, nearest HF SDR listener, and Maplore Ground + OpenNISAR cross-layer links for India/storm corridors.
- **India & Monsoon Reception Blind-Spot Map (`get_reception_blindspots`, `/api/v1/blindspots`, `blindspots.json`):** Quantifies open HF RX and radiosonde reception gaps across 7 dedicated India/Monsoon sub-corridors and 14 global regions with nearest-receiver distances, severity grades (`critical`, `severe`, `moderate`, `well_covered`), and RTL-SDR/Web-888 recruitment guidance.
- **Citable Verification Scorecard (`/api/v1/scorecard`):** Machine-readable citable forecast verification summary with independent craft counts, 95% confidence intervals, RS41 benchmark calibration, and attribution metadata.
- **Zero-Copy Snapshot Cache in `ambar-mcp`:** Replaced per-request JSON cloning with `RwLock<Arc<SnapshotCache>>`, expanded MCP from 7 to **10 strictly read-only tools** and 7 guided prompts, and surfaced Live Tie-Breakers + India Blind-Spots directly in the Svelte 5 observatory (`web-app/`).

## [0.3.0] - 2026-12-26

### Fixed (Scientific Integrity Overhaul)
- **Track-to-Craft Pairing Integrity:** Bound every balloon summary and its track points inside a single `EvaluatedBalloon` struct before sorting (eliminating positional zip cross-contamination), added a `> 250 kt` single-craft ingest jump guard, and retired the pre-v0.3 archive with a clean SQLite WAL baseline (`0` cross-craft shared fixes).
- **Native `0.25°` GRIB2 Wind Engine (`crates/ambar-core/src/native_grib.rs`):** Replaced coarse 12°/whole-degree Open-Meteo lookups with direct pure-Rust GRIB2 decoding (`grib 0.21`) of 6-hourly **ECMWF IFS 0.25° Open Data** (CC BY 4.0) and **NOAA GFS 0.25°** (Public Domain) across `u`, `v`, `t`, and geopotential height `gh`/`HGT` at `300-100 hPa`. Mean 10-city 250 hPa ECMWF gap dropped from `18.5 kt` to `0.42 kt`. The 12° grid is restricted to globe animation and explicitly labelled `"12° visual grid"`.
- **Exact Radiosonde Wind-Fix Matching & Geopotential Vertical Mapping:** Radiosondes are now scored and archived at their verified `8.0-15.5 km` wind fix `(wind_lat, wind_lon, wind_alt_m, wind_pressure_hpa, wind_ts)` rather than landing coordinates, interpolated against local model geopotential height instead of 1976 ISA. Live Vaisala RS41 ECMWF MAE dropped from `18.91 kt` to `7.1 ± 0.6 kt` (`4.55 m/s` RMSVE), aligned with WMO NH winter operational benchmarks.
- **90-180 Minute OLS Float Drift & Uncertainty:** Replaced 40-minute two-point finite differences with a local tangent-plane ordinary least-squares drift fit over 90-180 minutes, reporting per-fix `obs_uncertainty_kt` and comparing against Simpson path-averaged `0.25°` model winds.
- **Honest Statistics & Labels:** Added per-craft independent scoring with 95% confidence intervals, explicit `outliers_excluded` (`> 85 kt`) reporting, uncertainty-gated `better_model` calls, real archive span reporting, polygon region assignment (with dedicated `India` and honest `Other`), `live_1h` / `recent_6h` / `last_24h` recency filters, airborne-vs-finished radiosonde separation, strict `circumnavigator` (`>= 1.0` completed lap) vs. `stratospheric_float` labeling, and band + kinematic splitting of shared WSPR callsigns.
- **Strongly Typed MCP Schema Alignment:** Bound `ambar-mcp` directly to `ambar-core::model` structs, fixed all 5 live field-name mismatches (`err_ecmwf_vec_kt`, `circumnavigator`, `burst_float`, `forecast_48h`, `top_rx_links`) and `data/tracks/` path handling, and added real-ingest integration tests covering all advertised starter prompts.

## [0.2.0] - 2026-12-24

### Added
- **Fused Cosmic Globe + Instrumentation UI (`web-app/`):** Built on Svelte 5, Vite 6, MapLibre GL 5, and `@totemui/svelte` with a procedural spiral galaxy, 2,100 luminous 250 hPa jet-stream ribbons, RK2 +12h/+24h/+36h/+48h drift forecasts, ascending radiosonde spires, HF RX skywave arcs, and zero-shift layout chrome.
- **Dynamic Visitor-IP Local Sector (`web-app/src/lib/geo.ts`):** Automatic timezone + IP geolocation (`?loc=lat,lon,LABEL` override) driving the ATC scope radar, sector range ring, nearest-craft roster, and local RX gap indicator without browser GPS prompts.
- **Stratospheric Web Audio Sonification (`web-app/src/lib/audio.ts`):** Optional stratospheric drone, altitude-mapped pentatonic craft pings with FSK high-error alert shifts, HF intercept noise bed, and live VU monitor.
- **Standalone Citizen Field Guide (`/guide/`):** Dedicated 7-photo educational field guide covering pico balloons, radiosondes, HF skywave propagation, hardware specs, and a 5-step DIY launch handbook.
- **Open-Source Governance & Release Automation:** Contributor Covenant Code of Conduct, YAML issue forms, PR template, `CODEOWNERS`, path auto-labeler, Dependabot, full Rust + Svelte CI, and automated Linux `x86_64`/`aarch64` release builds.

### Fixed
- Fixed GA4 `gtag` wrapper in `web-app/src/lib/analytics.ts` to push `[object Arguments]` to `dataLayer` and wired GA4 telemetry across `/mcp/`, `/privacy/`, and `/terms/`.
- Made `web-app/vite.config.ts` portable (`AMBAR_OUT_DIR` env override, defaulting to `dist`) for external contributors and CI builds.
- Fixed Carto Dark-Matter continent visibility (`background` vs `water` layers) and guarded `optics.js` phase hashing and antipodal globe projections.

## [0.1.0] - 2026-12-23

### Added
- **Pure-Rust Telemetry & Verification Engine (`crates/ambar-core`, `crates/ambar-ingest`):** Single-binary 5-minute ingestor polling WSPR Live ClickHouse SQL, SondeHub Amateur & Radiosondes, and Open-Meteo ECMWF IFS 0.25° / NOAA GFS Seamless upper-air winds with an embedded SQLite WAL longitudinal archive.
- **Keyless Streamable HTTP MCP Server (`crates/ambar-mcp`):** Seven read-only MCP tools (`get_observatory_status`, `search_balloons`, `get_balloon_detail`, `search_radiosondes`, `get_hf_listeners`, `get_jet_stream_point`, `get_wind_verification_history`) plus `welcome_briefing` prompt, published on the Official MCP Registry (`com.ambarmesh/upper-air`) and Claude Connectors Directory.
- **Plugin & Discovery Manifests (`plugins/ambar-mcp/`):** Config-only manifests for Claude, ChatGPT/Codex, xAI Grok, NousResearch Hermes, and Cursor.
