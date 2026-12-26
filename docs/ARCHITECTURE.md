# Ambar Mesh Architecture

Ambar Mesh is designed as a self-contained, zero-daemon atmospheric observatory that fuses open volunteer radio telemetry with operational upper-air numerical weather prediction (NWP) grids every five minutes.

## End-to-End Data Flow

```mermaid
flowchart LR
  subgraph Feeds["Public Telemetry & NWP Feeds"]
    WSPR["WSPR Live ClickHouse SQL<br/>(20 mW HF solar pico balloons)"]
    SH["SondeHub & SondeHub Amateur<br/>(403 MHz radiosondes + APRS/Horus)"]
    OM["Native 0.25° GRIB2 Open Data<br/>(ECMWF IFS CC BY 4.0 & NOAA GFS)"]
  end

  subgraph Rust["Pure-Rust Engine (Apache-2.0)"]
    ING["ambar-ingest<br/>5-min poll · native GRIB2 + SQLite WAL"]
    CORE["ambar-core<br/>0.25° GRIB2 · OLS drift · CAT · Blindspots"]
    SQL["SQLite WAL Archive<br/>(embedded rusqlite, zero DB daemon)"]
    MCP["ambar-mcp<br/>10-Tool MCP + /api/v1/* OpenAPI 3.1 REST"]
  end

  subgraph Clients["Public Interfaces"]
    JSON["Atomic Snapshots + AMBGRID2<br/>fleet · disagreement · blindspots · rx · status"]
    UI["Svelte 5 Observatory (web-app/)<br/>MapLibre GL 5 · Cosmic Optics · Web Audio"]
    GUIDE["Citizen Field Guide (/guide/)"]
    AGENTS["AI Agents<br/>Claude · ChatGPT · Grok · Hermes · Cursor"]
  end

  WSPR --> ING
  SH --> ING
  OM --> ING
  ING --> CORE
  CORE --> SQL
  CORE --> JSON
  SQL -. "read-only" .-> MCP
  JSON -. "read-only" .-> MCP
  JSON --> UI
  MCP --> AGENTS
```

## Components

### 1. `crates/ambar-core` (Domain & Atmospheric Physics)
- **Telemetry normalization:** Decodes WSPR Type 1/2/3 solar pico-balloon telemetry (6-character Maidenhead grids, solar voltage, altitude, board temperature) alongside SondeHub Amateur balloons and operational 403 MHz weather radiosondes (`Vaisala RS41`, `Meteomodem M20`, `iMet-4`, `Meisei`, `Changwang`).
- **Native 0.25° GRIB2 wind engine (`native_grib.rs`, `wind.rs`):** Directly downloads and decodes 6-hourly **ECMWF IFS 0.25° Open Data** (CC BY 4.0) and **NOAA GFS 0.25°** (Public Domain) GRIB2 byte-ranges (`u`, `v`, `t`, `gh`/`HGT` at `300–100 hPa`), matching craft altitude to local model geopotential height before log-pressure vector interpolation. The coarse 12° `jet_250.json` grid is strictly restricted to WebGL globe animation.
- **Drift hygiene & physical analysis (`wspr.rs`, `analysis.rs`):** Estimates grid-quantized balloon drift via 90–180 minute local tangent-plane OLS with per-fix uncertainty (`obs_uncertainty_kt`) against Simpson path-averaged native `0.25°` model winds, splits shared WSPR callsigns by band + kinematics (`<= 250 kt` jump guard), scores radiosondes at their exact `8.0–15.5 km` wind fix, and computes live ECMWF-vs-GFS disagreement tie-breakers, 5-level vertical shear/CAT proxies (`NOT FOR NAVIGATION`), and India/Monsoon reception blind spots.
- **Trajectory advection (`advect.rs`):** Antimeridian-safe 2nd-order Runge-Kutta (RK2) hourly forward drift forecasts (`+12h`, `+24h`, `+36h`, `+48h`) advected along the live global 250 hPa jet stream.
- **Embedded archive (`archive.rs`):** Append-only SQLite WAL (`rusqlite` bundled) storing deduplicated craft observations, hourly verification ticks, and corridor rollups inside a single file with zero external database server.

### 2. `crates/ambar-ingest` (5-Minute Telemetry Ingestor)
- Compiled release binary invoked on a 5-minute schedule (systemd timer, cron, or container scheduler).
- Writes atomic snapshot JSON artifacts (`fleet.json`, `rx_stations.json`, `jet_250.json`, `timeseries.json`, `status.json`, and per-craft `tracks/*.json`) via temp-file + rename so readers never see partial writes.

### 3. `crates/ambar-mcp` (Keyless Streamable HTTP MCP Server)
- Read-only JSON-RPC 2.0 Streamable HTTP server (`POST /mcp`, discovery card at `GET /mcp/server-card`) backed directly by the static snapshots and read-only SQLite WAL connection.
- Exposes **10 strictly read-only MCP tools** (`get_observatory_status`, `get_sky_above`, `get_model_disagreement`, `get_reception_blindspots`, `search_balloons`, `get_balloon_detail`, `search_radiosondes`, `get_hf_listeners`, `get_jet_stream_point`, `get_wind_verification_history`), 7 guided prompts, and a unified **OpenAPI 3.1 REST API (`/api/v1/*`)** over a zero-copy `Arc<SnapshotCache>`.
- Companion config-only manifests live under `plugins/ambar-mcp/` (zero executable code).

### 4. `web-app/` (Observatory UI) & `web/guide/` (Citizen Field Guide)
- **Observatory (`web-app/`):** Built with Svelte 5, TypeScript, Vite 6, MapLibre GL 5, and `@totemui/svelte` (MIT). Layers a procedural spiral galaxy (`galaxy.js`) and 250 hPa jet ribbons / skywave arcs / radiosonde spires (`optics.js`) directly beneath fixed-geometry ATC instrumentation panels, visitor-IP local sector detection (`geo.ts`), and optional Web Audio stratospheric sonification (`audio.ts`).
- **Field Guide (`web/guide/`):** Standalone static handbook introducing solar pico balloons, radiosondes, HF SDR listening, and open-hardware specs.

## Security & Trust Boundaries
- `ambar-ingest` and `ambar-mcp` require **zero inbound write APIs** and **zero user accounts**.
- All external telemetry sources are unauthenticated public amateur radio and meteorological feeds.
- `ambar-mcp` opens the SQLite archive strictly read-only and serves bounded responses behind a reverse proxy.
- See [SECURITY.md](../SECURITY.md) for responsible disclosure (`hello@maplore.in`).
