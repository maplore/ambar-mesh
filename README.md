<div align="center">

# AMBAR MESH

**Live Global Upper-Air Observatory & Verified Wind Forecast-Error Engine (10 to 35 km).**

*Solar pico balloons, operational weather radiosondes, volunteer HF receivers, and continuous ECMWF IFS vs. NOAA GFS wind verification in one single-binary Rust engine and zero-build 3D globe.*

<p>
  <a href="https://ambarmesh.com/"><img src="https://img.shields.io/badge/Live_Observatory-ambarmesh.com-f5e3ae?style=flat-square&labelColor=0b0f19" alt="Live Observatory" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/Core_License-Apache--2.0-111827?style=flat-square" alt="Apache-2.0 License" /></a>
  <a href="docs/DATA_SCHEMA.md"><img src="https://img.shields.io/badge/Live_Feeds-CC_BY_4.0-111827?style=flat-square" alt="CC BY 4.0 Open Data" /></a>
  <a href="crates/ambar-core"><img src="https://img.shields.io/badge/Engine-Rust_%C2%B7_6.6_MB-111827?style=flat-square" alt="Rust 6.6 MB Binary" /></a>
  <a href="METHODOLOGY.md"><img src="https://img.shields.io/badge/Archive-SQLite_WAL_%2B_NDJSON-111827?style=flat-square" alt="Embedded SQLite WAL" /></a>
  <a href=".github/workflows/ci.yml"><img src="https://img.shields.io/badge/Frontend-Zero--Build_WebGL-10b981?style=flat-square" alt="Zero-Build WebGL" /></a>
</p>

<p>
  <a href="https://ambarmesh.com/"><strong>Live Globe</strong></a> &nbsp;·&nbsp;
  <a href="https://ambarmesh.com/#atmosphere"><strong>Altitude Lab</strong></a> &nbsp;·&nbsp;
  <a href="https://ambarmesh.com/#scope"><strong>Citizen DIY Guide</strong></a> &nbsp;·&nbsp;
  <a href="METHODOLOGY.md"><strong>Methodology</strong></a> &nbsp;·&nbsp;
  <a href="docs/DATA_SCHEMA.md"><strong>Data Schema</strong></a> &nbsp;·&nbsp;
  <a href="https://ambarmesh.com/llms.txt"><strong>llms.txt</strong></a>
</p>

<br />

<a href="https://ambarmesh.com/">
  <img src="web/og/ambar-og.png" alt="Ambar Mesh — Live Global Upper-Air Observatory (10 to 35 km)" width="100%" />
</a>

</div>

---

## Why Ambar Mesh Exists

Between surface weather stations (`0 km`) and polar-orbiting satellites (`500+ km`) lies Earth's steering layer: the **10 to 35 km upper troposphere and lower stratosphere**. Jet streams here steer tropical cyclones, monsoons, atmospheric rivers, and transoceanic aviation — yet large swaths of the tropical oceans, South Asia, Africa, and the Southern Hemisphere have sparse operational balloon soundings.

Every day, hundreds of lightweight **solar pico balloons** (`< 20 g`, battery-free foil envelopes riding jet streams for months or years) and **weather radiosondes** (Vaisala RS41, Meteomodem M20, iMet-4, Meisei, Changwang climbing to 35 km) broadcast live position, altitude, and drift telemetry over open amateur and meteorological radio networks (**WSPR Live** and **SondeHub**).

**Ambar Mesh** fuses those open radio streams into a single auditable Rust engine that:
1. Tracks every active solar float, climbing radiosonde, and wideband HF SDR listener worldwide in real time.
2. Compares **measured in-situ upper-air winds** against operational **ECMWF IFS 0.25°** and **NOAA GFS** model profiles every five minutes.
3. Persists every verified observation into an **append-only SQLite WAL + daily NDJSON time-series archive** so model forecast errors over remote corridors compound into an auditable historical record instead of vanishing off the screen.

---

## Explore the Four Live Surfaces

| Surface | What You Can Do | Route |
| :--- | :--- | :--- |
| **Sky** | Explore a transparent MapLibre GL v5 3D globe floating in procedural 3D parallax starfields with slow 250 hPa jet-stream ribbons, astronomical twilight terminator, distinct living optics for solar floats, drift divergences (`> 15 kt`), climbing sondes, HF skywave arcs, and optional generative stratosphere audio. | [`ambarmesh.com`](https://ambarmesh.com/) |
| **Tour** | Step through a six-stop guided tour dynamically generated from the highest-signal flights, sharpest forecast errors, longest-endurance circumnavigators, and furthest HF hops active right now. | [`ambarmesh.com/#voyage`](https://ambarmesh.com/#voyage) |
| **Altitude** | Inspect a live `0–36 km` altitude-by-longitude cross-section (click any point to fly to it), polar ECMWF vs. GFS vector error interferometer, sunlit/nocturnal float split, HF band spectrum, and the live **SQLite verified forecast-error time-series** + **7-day corridor MAE leaderboard**. | [`ambarmesh.com/#atmosphere`](https://ambarmesh.com/#atmosphere) |
| **Guide** | A citizen upper-air field guide and 5-step DIY handbook covering how solar pico balloons, radiosondes, and SDR ground receivers work, real flight stories, hardware specs, and links to listen or launch your own. | [`ambarmesh.com/#scope`](https://ambarmesh.com/#scope) |

---

## System Architecture

```mermaid
flowchart LR
    WSPR["WSPR Live ClickHouse SQL<br/>(~6.4M spots / 24h)"] --> ING
    SONDE["SondeHub v2 Streams<br/>(Amateur + Radiosondes)"] --> ING
    NWP["Open-Meteo Upper-Air<br/>(ECMWF IFS 0.25° & NOAA GFS)"] --> ING

    subgraph ENGINE["ambar-ingest (Single 6.6 MB Rust Binary · 5-min cadence)"]
        ING["Ingest & Drift Hygiene<br/>(40m / 20km baseline)"] --> VER["ISA Log-Pressure<br/>Wind Verification + 48h RK2"]
        VER --> DB["Embedded SQLite WAL<br/>+ Daily NDJSON Archive"]
        VER --> PUB["Atomic JSON Publisher"]
    end

    DB -->|"export-csv / 7d rollups"| PUB
    PUB -->|"fleet / rx / jet / timeseries / status"| WEB["Zero-Build ES Module UI<br/>(MapLibre GL v5 3D Globe + Optics)"]
```

---

## License

| Component | Scope | License |
| :--- | :--- | :--- |
| **Rust Engine & CLI** | `crates/ambar-core`, `crates/ambar-ingest` (telemetry ingestion, ISA wind verification, RK2 advection, SQLite WAL archiver, CSV exporter) | **[Apache-2.0](LICENSE)** |
| **Observatory Frontend** | `web/` zero-build ES module 3D WebGL globe, optics renderer, altitude lab, and citizen DIY guide | **[Apache-2.0](LICENSE)** |
| **Live Public Snapshots & Docs** | Live JSON endpoints (`ambarmesh.com/data/*`), `llms.txt`, `llms-full.txt`, and verification methodology | **[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)** |

---

---

## Connect AI Agents (Keyless MCP — Claude, ChatGPT, Grok, Hermes, Cursor)

Ambar Mesh ships a standalone `4.3 MB` pure-Rust Streamable HTTP MCP server ([`crates/ambar-mcp/`](crates/ambar-mcp)) backed directly by the live 5-minute snapshots and read-only SQLite WAL archive — **no API key or account required**:

```json
{
  "mcpServers": {
    "ambar": {
      "type": "streamable-http",
      "url": "https://ambarmesh.com/mcp"
    }
  }
}
```

- **Claude Code:** `claude mcp add --transport http ambar https://ambarmesh.com/mcp`
- **NousResearch Hermes:** `hermes mcp add ambar --url https://ambarmesh.com/mcp`
- **xAI Grok:** `grok mcp add ambar --transport http https://ambarmesh.com/mcp`
- **In-Repo Plugin Manifests & Discovery:** [`plugins/ambar-mcp/`](plugins/ambar-mcp/README.md) · [`web/.well-known/mcp.json`](web/.well-known/mcp.json) · [`web/mcp/index.html`](web/mcp/index.html)

### Available MCP Tools (7 Read-Only) & Onboarding Prompts (5 Native)

| Tool | Purpose |
| :--- | :--- |
| `get_observatory_status` | Live active fleet counts, ECMWF IFS vs. NOAA GFS MAE/RMSE scoreboard, 250 hPa peak jet speed, SQLite archive totals, and freshness. |
| `search_balloons` | Filter active solar pico balloons by callsign, hardware, mission lens, zone, altitude, or wind forecast error (`{}` returns top 10). |
| `get_balloon_detail` | Live telemetry, pressure (hPa), ECMWF/GFS vector errors, 48h RK2 advection endpoint, top HF listeners, and recent SQLite history. |
| `search_radiosondes` | Search active 24h operational weather radiosondes (Vaisala RS41, Meteomodem M20, iMet-4, Meisei, Changwang). |
| `get_wind_verification_history` | Query embedded SQLite WAL archive for hourly ECMWF vs. GFS MAE/bias curves (`1–168h`) and 7-day regional corridor rankings. |
| `get_hf_listeners` | Query ~1,900 volunteer wideband HF SDR listeners by callsign, zone, HF band (`40m`–`10m`), or skywave range. |
| `get_jet_stream_point` | Bilinearly interpolate the live global `250 hPa` (~10.4 km) ECMWF IFS jet-stream wind vector at any `(lat, lon)`. |

**Native MCP Onboarding Prompts (`prompts/list` & `prompts/get`):** `welcome_briefing` (live sky briefing + 5 starter questions), `wind_forecast_audit`, `track_solar_floats`, `jet_stream_check`, and `remote_corridor_blindspots`.

## Operational Footprint

Measured on a standard Linux VPS running the release binary (`cargo build --release --bin ambar-ingest`):

| Metric | Measured Value |
| :--- | :--- |
| **Binary size** | `6.6 MB` stripped LTO binary (statically bundles SQLite via `rusqlite`, pure-Rust TLS via `rustls`) |
| **Peak memory (RSS)** | `~42 MB` during full global ingest (`MemoryMax=192M` systemd ceiling) |
| **End-to-end ingest latency** | `~7.8 s` per 5-minute cycle (WSPR ClickHouse + SondeHub + ECMWF/GFS + SQLite WAL + atomic JSON) |
| **External database server** | None — single embedded SQLite WAL file + append-only daily NDJSON stream |
| **Frontend build step** | None — 8 native ES modules (`web/js/*.js`), zero bundler or Node runtime required |

---

## Quickstart (Run Locally in 30 Seconds)

### Prerequisites
- **Rust 1.78+** (`rustup` with `cargo`, `rustfmt`, `clippy`)
- Any static HTTP server (e.g., `python3 -m http.server`) to preview `web/`

### 1. Clone, test, and build

```bash
git clone https://github.com/maplore/ambar-mesh.git
cd ambar-mesh

# Run unit tests & strict clippy checks
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

# Build the optimized single binary
cargo build --release --bin ambar-ingest
```

### 2. Run one live global ingest & archive cycle

```bash
./target/release/ambar-ingest run \
  --out-dir ./web/data \
  --cache-dir ./cache \
  --archive-dir ./archive
```

This fetches live WSPR + SondeHub + ECMWF/GFS upper-air winds, writes deduplicated verified observations into `./archive/ambar_ts.sqlite3` and `./archive/daily/obs-YYYY-MM-DD.ndjson`, and atomically populates `./web/data/{fleet,rx_stations,jet_250,timeseries,status}.json`.

### 3. Open the 3D Observatory locally

```bash
python3 -m http.server 8080 --directory web
# Open http://localhost:8080/
```

### 4. Export verified observations to CSV

```bash
./target/release/ambar-ingest export-csv \
  --archive-dir ./archive \
  --out ./ambar-verified-30d.csv \
  --days 30
```

---

## Repository Structure

```text
ambar-mesh/
├── Cargo.toml                       # Rust workspace manifest (Apache-2.0, LTO release profile)
├── crates/
│   ├── ambar-core/src/
│   │   ├── wspr.rs                  # WSPR Live ClickHouse SQL queries & telemetry decoding
│   │   ├── sondehub.rs              # SondeHub v2 amateur balloon & synoptic radiosonde client
│   │   ├── wind.rs                  # Open-Meteo ECMWF IFS 0.25° & NOAA GFS vertical profiles + 250 hPa cube
│   │   ├── advect.rs                # Antimeridian-safe 48-hour RK2 forward drift trajectories
│   │   ├── archive.rs               # Embedded SQLite WAL + daily NDJSON deduplicated time-series store
│   │   ├── geo.rs                   # Maidenhead grid math, ISA pressure conversion, geodesic bearings
│   │   └── model.rs                 # Core domain & JSON serialization structs
│   ├── ambar-ingest/src/main.rs     # Single-binary CLI (`run`, `export-csv`)
│   └── ambar-mcp/src/main.rs        # Keyless Streamable HTTP MCP server (7 tools + 5 onboarding prompts)
├── web/
│   ├── index.html                   # Observatory shell, JSON-LD @graph, OpenGraph + Twitter metadata
│   ├── style.css                    # Dark obsidian IBM Plex Sans + Syne instrument stylesheet
│   ├── js/                          # 8 zero-build ES modules (main, state, galaxy, optics, atmosphere, inspector, audio, analytics)
│   ├── img/                         # Self-hosted CC-licensed citizen balloon & SDR photography
│   ├── og/                          # 1200×630 OpenGraph image (PNG/JPG) & 6s H.264 looping video
│   ├── llms.txt & llms-full.txt     # Machine-readable AI discovery & endpoint manifests
│   └── sitemap.xml                  # Image + video XML sitemap
├── plugins/ambar-mcp/               # Config-only plugin manifests (Claude, ChatGPT, Grok, Hermes, Cursor)
├── docs/DATA_SCHEMA.md              # Live JSON, SQLite WAL, and CSV export schemas
├── METHODOLOGY.md                   # Atmospheric math, drift hygiene, and verification caveats
├── CONTRIBUTING.md                  # Contribution guidelines & local verification commands
├── SECURITY.md                      # Security & data provenance policy
└── .github/workflows/ci.yml         # Automated Rust fmt, clippy, tests, release build & JS checks
```

---

## Data Sources & Attribution

- **WSPR Live** (`db1.wspr.live`) — open ClickHouse mirror of Weak Signal Propagation Reporter decodes.
- **SondeHub & SondeHub Amateur** (`api.v2.sondehub.org`) — open volunteer radiosonde and amateur high-altitude balloon telemetry.
- **Open-Meteo** — operational **ECMWF IFS 0.25°** and **NOAA GFS** upper-air pressure-level wind grids (`300–100 hPa`).
- **MapLibre GL JS** & **CARTO Dark Matter** — open WebGL globe rendering.
- **Citizen Field Guide Photography** — CC-licensed Wikimedia Commons contributors (credited inline in `web/index.html`).

---

## Contributing & Security

- Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request and run `./scripts/verify-local.sh` to validate Rust formatting, strict clippy, unit tests, and ES module syntax.
- Report security issues privately per [SECURITY.md](SECURITY.md) (`hello@maplore.in`).
