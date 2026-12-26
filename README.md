<div align="center">

# AMBAR MESH

**Live Global Upper-Air Observatory & Verified Wind Forecast-Error Engine (10 to 35 km).**

*Solar pico balloons, operational weather radiosondes, volunteer HF SDR receivers, and continuous ECMWF IFS vs. NOAA GFS wind verification in one self-contained Rust engine, Svelte 5 cosmic observatory, and keyless MCP server.*

<p>
  <a href="https://ambarmesh.com/"><img src="https://img.shields.io/badge/Live_Observatory-ambarmesh.com-f5e3ae?style=flat-square&labelColor=0b0f19" alt="Live Observatory" /></a>
  <a href="https://github.com/maplore/ambar-mesh/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/maplore/ambar-mesh/ci.yml?branch=main&style=flat-square&label=CI&labelColor=0b0f19" alt="CI Status" /></a>
  <a href="https://github.com/maplore/ambar-mesh/releases/latest"><img src="https://img.shields.io/github/v/release/maplore/ambar-mesh?style=flat-square&label=Release&color=3ee0a8&labelColor=0b0f19" alt="Latest Release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-111827?style=flat-square&labelColor=0b0f19" alt="Apache-2.0 License" /></a>
  <a href="https://ambarmesh.com/mcp/"><img src="https://img.shields.io/badge/MCP-Keyless_HTTP-7aa8ff?style=flat-square&labelColor=0b0f19" alt="Keyless MCP Server" /></a>
  <a href="https://github.com/maplore/ambar-mesh/discussions"><img src="https://img.shields.io/badge/Community-Discussions-10b981?style=flat-square&labelColor=0b0f19" alt="GitHub Discussions" /></a>
</p>

<p>
  <a href="https://ambarmesh.com/"><strong>Live Globe</strong></a> &nbsp;·&nbsp;
  <a href="https://ambarmesh.com/guide/"><strong>Citizen Field Guide</strong></a> &nbsp;·&nbsp;
  <a href="https://ambarmesh.com/mcp/"><strong>MCP & API Docs</strong></a> &nbsp;·&nbsp;
  <a href="https://ambarmesh.com/api/v1/openapi.json"><strong>OpenAPI 3.1</strong></a> &nbsp;·&nbsp;
  <a href="docs/ARCHITECTURE.md"><strong>Architecture</strong></a> &nbsp;·&nbsp;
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

Between `10` and `35 km` above Earth, planetary jet streams steer storms, aviation corridors, and monsoons — yet operational radiosonde launches remain heavily concentrated over North America, Europe, and East Asia while vast stretches of the tropical oceans and Southern Hemisphere stay sparsely sampled.

At the same time, hundreds of amateur radio operators and citizen scientists fly **sub-20 gram solar superpressure pico balloons** broadcasting `10–25 mW` WSPR and APRS packets across oceans to ~`1,900` volunteer wideband HF SDR receivers, while hundreds of operational weather radiosondes (`Vaisala RS41`, `Meteomodem M20`, `iMet-4`, `Meisei`, `Changwang`) report live vertical soundings through SondeHub.

**Ambar Mesh** fuses these open networks every five minutes, compares observed stratospheric drift and sounding winds directly against operational **ECMWF IFS 0.25°** and **NOAA GFS** upper-air forecasts, logs every verified measurement into an embedded **SQLite WAL** time-series archive, and exposes the result through a live 3D observatory a keyless **Streamable HTTP MCP server (10 read-only tools)**, and a unified **OpenAPI 3.1 REST API (`/api/v1/*`)** sharing one Rust core.

---

## What You Can Explore Live

| Surface | Description | Link |
| :--- | :--- | :--- |
| **Live Sector Globe** | Interactive 3D WebGL globe suspended in a procedural Milky Way starfield with `2,100` live 250 hPa jet-stream ribbons, pulsing solar pico floats, `+12h/+24h/+36h/+48h` RK2 drift forecasts, ascending radiosonde spires, HF RX skywave arcs, visitor-IP local sector radar, and optional Web Audio stratospheric sonification. | [`ambarmesh.com`](https://ambarmesh.com/) |
| **RF Intercept & Archive Views** | Built-in instrument modes inside the observatory for inspecting HF band propagation, regional listening-mesh coverage gaps, ECMWF vs. GFS forecast-error series, and corridor verification leaderboards. | [`ambarmesh.com`](https://ambarmesh.com/) |
| **Citizen Field Guide** | Standalone illustrated field guide and 5-step DIY handbook covering solar pico balloons, weather radiosondes, SDR ground stations, hardware specs, and how to listen or launch. | [`ambarmesh.com/guide/`](https://ambarmesh.com/guide/) |
| **Keyless MCP Endpoint** | Connect Claude, ChatGPT, Grok, Hermes, or Cursor to 7 live strictly read-only upper-air tools with zero API key or account setup. | [`ambarmesh.com/mcp/`](https://ambarmesh.com/mcp/) |

---

## Architecture Overview

```mermaid
flowchart LR
  WSPR["WSPR Live<br/>(ClickHouse SQL)"] --> ING["ambar-ingest<br/>(Single Rust Binary · ~45 MB RSS)"]
  SH["SondeHub & Amateur<br/>(gzip JSON)"] --> ING
  OM["Open-Meteo<br/>(ECMWF IFS 0.25° + NOAA GFS)"] --> ING
  ING --> SQL["Embedded SQLite WAL<br/>+ Daily NDJSON Archive"]
  ING --> PUB["Atomic Static JSON<br/>fleet · rx · jet_250 · timeseries · status"]
  SQL -. "read-only" .-> MCP["ambar-mcp<br/>(Keyless Streamable HTTP)"]
  PUB -. "read-only" .-> MCP
  PUB --> WEB["Svelte 5 Observatory (web-app/)<br/>MapLibre GL 5 · Cosmic Optics · Web Audio"]
```

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for detailed component specs and trust boundaries.

---

## Keyless MCP Server for AI Agents

Ambar Mesh ships a pure-Rust Streamable HTTP MCP server ([`crates/ambar-mcp/`](crates/ambar-mcp)) backed by the live 5-minute snapshots and read-only SQLite WAL archive — **no API key or account required**:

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

- **Claude Web / Desktop:** Live in the **Claude Connectors Directory** (`Ambar Mesh`), or via CLI: `claude mcp add --transport http ambar https://ambarmesh.com/mcp`
- **Official MCP Registry:** Published as `com.ambarmesh/upper-air`
- **NousResearch Hermes:** `hermes mcp add ambar --url https://ambarmesh.com/mcp`
- **xAI Grok:** `grok mcp add ambar --transport http https://ambarmesh.com/mcp`
- **Config-Only Plugin Repo & Manifests:** [`maplore/ambar-mcp`](https://github.com/maplore/ambar-mcp) · [`plugins/ambar-mcp/`](plugins/ambar-mcp/README.md) · [`web/.well-known/mcp.json`](web/.well-known/mcp.json)

---

## Quick Start (Self-Host or Contribute)

### Option A — Prebuilt Linux Binaries (`x86_64` & `aarch64`)
Download the latest verified release tarball and `SHA256SUMS.txt` from [GitHub Releases](https://github.com/maplore/ambar-mesh/releases/latest):

```bash
tar -xzf ambar-mesh-v0.4.0-linux-x86_64.tar.gz
cd ambar-mesh-v0.4.0-linux-x86_64
./ambar-ingest run --out-dir ./data --cache-dir ./cache --archive-dir ./archive
./ambar-mcp --bind 127.0.0.1:8964 --data-dir ./data --archive-dir ./archive
```

### Option B — Build From Source (Rust + Svelte 5)
```bash
git clone https://github.com/maplore/ambar-mesh.git
cd ambar-mesh

# Verify Rust formatting, strict clippy, unit tests, Svelte build, and manifests
./scripts/verify-local.sh

# Run one live ingest tick
cargo run --release --bin ambar-ingest -- run \
  --out-dir ./data \
  --cache-dir ./cache \
  --archive-dir ./archive

# Start local Svelte 5 dev server
cd web-app && npm ci && npm run dev
```

### Option C — Docker
```bash
docker build -t ambar-mesh .
# Run one ingest tick
docker run --rm -v ambar_data:/var/lib/ambar --entrypoint /usr/local/bin/ambar-ingest ambar-mesh \
  run --out-dir /var/lib/ambar/data --cache-dir /var/lib/ambar/cache --archive-dir /var/lib/ambar/archive
# Serve read-only MCP on :8964
docker run -d -p 8964:8964 -v ambar_data:/var/lib/ambar ambar-mesh
```

---

## Repository Structure

```text
ambar-mesh/
├── crates/
│   ├── ambar-core/                  # Native 0.25° GRIB2 ECMWF/GFS engine, OLS drift, CAT/disagreement/blindspot analysis, SQLite WAL
│   ├── ambar-ingest/                # Single-binary 5-minute telemetry ingestor & archive writer
│   └── ambar-mcp/                   # Keyless Streamable HTTP MCP server (7 read-only tools + prompts)
├── web-app/                         # Svelte 5 + TypeScript + Vite 6 + MapLibre GL 5 + @totemui/svelte UI
│   ├── src/App.svelte               # Sector / RF Intercept / Archive zero-shift instrumentation shell
│   └── src/lib/                     # Cosmic galaxy/optics renderer, visitor-IP geo, Web Audio, GA4 loader
├── web/                             # Static public site, compiled bundle, Field Guide, MCP docs, SEO/AI files
│   ├── guide/index.html             # Standalone 7-photo Citizen Field Guide
│   ├── mcp/index.html               # Interactive MCP onboarding docs
│   ├── llms.txt & llms-full.txt     # Machine-readable AI discovery manifests
│   └── sitemap.xml                  # Image + video XML sitemap
├── plugins/ambar-mcp/               # Config-only MCP plugin manifests (zero executable code)
├── docs/
│   ├── ARCHITECTURE.md              # End-to-end system architecture & trust boundaries
│   └── DATA_SCHEMA.md               # Live JSON, SQLite WAL, and CSV schemas
├── Dockerfile                       # Multi-stage Rust builder → slim runtime container
├── CITATION.cff                     # BibTeX / APA academic citation metadata
├── CHANGELOG.md                     # SemVer release history
├── METHODOLOGY.md                   # Atmospheric math, drift hygiene, and scientific caveats
├── CONTRIBUTING.md                  # Contribution guide, PR workflow & local verification
├── CODE_OF_CONDUCT.md               # Contributor Covenant 2.1 (hello@maplore.in)
├── SECURITY.md                      # Responsible disclosure & data provenance policy
└── .github/                         # CI (Rust + Svelte + manifests), Release builds, Auto-labeler, Dependabot
```

---

## Data Sources & Attribution

- **WSPR Live** (`db1.wspr.live`) — open ClickHouse mirror of Weak Signal Propagation Reporter decodes.
- **SondeHub & SondeHub Amateur** (`api.v2.sondehub.org`) — open volunteer radiosonde and amateur high-altitude balloon telemetry.
- **Open-Meteo** — operational **ECMWF IFS 0.25°** and **NOAA GFS** upper-air pressure-level wind grids (`300–100 hPa`).
- **MapLibre GL JS**, **`@totemui/svelte` (MIT)**, & **CARTO Dark Matter** — open WebGL globe & instrumentation UI.
- **Citizen Field Guide Photography** — CC-licensed Wikimedia Commons contributors (credited inline in `web/guide/index.html`).

---

## Contributing, Community & Security

- **Discussions & Launch Logs:** Share flights, SDR setups, and ideas in [GitHub Discussions](https://github.com/maplore/ambar-mesh/discussions).
- **Starter Issues:** Browse [`good first issue`](https://github.com/maplore/ambar-mesh/labels/good%20first%20issue) and [`help wanted`](https://github.com/maplore/ambar-mesh/labels/help%20wanted) and read [CONTRIBUTING.md](CONTRIBUTING.md).
- **License:** Open-source under [Apache-2.0](LICENSE) (see [NOTICE](NOTICE)); live open telemetry feeds are CC BY 4.0.
- **Security:** Report vulnerabilities privately per [SECURITY.md](SECURITY.md) (`hello@maplore.in`).
