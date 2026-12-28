# Ambar Mesh MCP Plugin

Configuration-only Agent Plugin connecting **Claude**, **ChatGPT / Codex**, **Grok**, **Hermes**, and **Cursor** to the live **Ambar Mesh** global upper-air observatory (`https://ambarmesh.com/mcp`), **operated by [Maplore](https://maplore.in/)**.

Contains zero local executable code, zero API keys, and zero secrets — only static plugin manifests and an explicit-use skill pointing to Maplore's keyless, strictly read-only Streamable HTTP endpoint (which shares the exact same open-source Rust core as the OpenAPI 3.1 REST API at `https://ambarmesh.com/api/v1/openapi.json`).

## Operator, Scope & Privacy Disclosure

- **Operator:** **Maplore** ([`https://maplore.in/`](https://maplore.in/) · `hello@maplore.in`).
- **Explicit selection only:** The included skill (`skills/ambar-upper-air/SKILL.md`) is scoped strictly to explicit Ambar Mesh requests or existing user selection. Generic weather, aviation, or amateur radio prompts and plain greetings do not trigger calls to the hosted service.
- **Hosted-only read-only endpoint:** Tool calls are sent to Maplore's hosted Streamable HTTP server at `https://ambarmesh.com/mcp` (`trust: untrusted` in Hermes config). All tools are read-only and require no account or API key. The server logs only timestamp, tool name, latency, success/error status, and client user-agent without storing IP addresses, prompts, or tool arguments (see [`https://ambarmesh.com/privacy/`](https://ambarmesh.com/privacy/)).
- **Runtime tool definitions:** The live tool list is served by `https://ambarmesh.com/mcp` at runtime and is not covered by a pinned commit SHA of this configuration repository.

## Tools (10 Read-Only)

| Tool | Description |
| :--- | :--- |
| `get_observatory_status` | Live fleet counts, independent-craft ECMWF IFS vs. NOAA GFS MAE/RMSE scoreboard, RS41 benchmark, 250 hPa peak jet, and SQLite archive span. |
| `get_sky_above` | Native 0.25° 5-level (`300–100 hPa`) ECMWF & GFS wind/temp/geopotential profile, vertical shear, Richardson `Ri` CAT proxy (NOT FOR NAVIGATION), nearby crafts, and nearest HF RX. |
| `get_model_disagreement` | Global 250 hPa `|ECMWF - GFS|` divergence stats, top weather-system hotspots, and live physical balloon/RS41 tie-breakers. |
| `get_reception_blindspots` | India & Monsoon 7-sector and 14-region open upper-air reception coverage gaps, nearest-RX distances, and recruitment notes. |
| `search_balloons` | Filter solar pico balloons by recency window (`live_1h`, `recent_6h`, `last_24h`), callsign, hardware, mission (`circumnavigator`, `stratospheric_float`, `model_divergence`, `data_sparse`), zone, altitude, or error. |
| `get_balloon_detail` | Telemetry, geopotential pressure, 90–180 min OLS drift + uncertainty, ECMWF/GFS errors, 48h RK2 forecast endpoint, top HF RX links, and clean SQLite history. |
| `search_radiosondes` | Search operational 24h weather radiosondes (airborne-first, sorted by live height; Vaisala RS41, Meteomodem M20, iMet-4, Meisei, Changwang). |
| `get_wind_verification_history` | Archived hourly ECMWF vs. GFS MAE/bias curves and regional corridor rankings with craft counts and 95% CIs. |
| `get_hf_listeners` | Query ~1,900 volunteer wideband HF SDR listeners by callsign, zone, HF band (`40m`–`10m`), or skywave range. |
| `get_jet_stream_point` | Native 0.25° bilinear 250 hPa (~10.4 km) ECMWF IFS or NOAA GFS jet-stream wind vector at any `(lat, lon)`. |

## Install

- **Claude Code:** `claude mcp add --transport http ambar https://ambarmesh.com/mcp`
- **Hermes:** `hermes mcp add ambar --url https://ambarmesh.com/mcp`
- **Grok:** `grok mcp add ambar --transport http https://ambarmesh.com/mcp`
- **REST / OpenAPI 3.1:** `https://ambarmesh.com/api/v1/openapi.json`

Operator: [Maplore](https://maplore.in/) · Source: [`maplore/ambar-mesh`](https://github.com/maplore/ambar-mesh) · Docs: `https://ambarmesh.com/mcp/` · Privacy: `https://ambarmesh.com/privacy/` · Contact: `hello@maplore.in`
