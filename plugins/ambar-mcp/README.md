# Ambar Mesh MCP Plugin

Configuration-only Agent Plugin connecting **Claude**, **ChatGPT / Codex**, **Grok**, **Hermes**, and **Cursor** to the live **Ambar Mesh** global upper-air observatory (`https://ambarmesh.com/mcp`).

Contains zero local executable code, zero API keys, and zero secrets — only static plugin manifests pointing to the keyless, strictly read-only Streamable HTTP endpoint.

## Tools (7 Read-Only)

| Tool | Description |
| :--- | :--- |
| `get_observatory_status` | Live fleet counts, global ECMWF IFS vs. NOAA GFS MAE/RMSE scoreboard, 250 hPa peak jet speed, and SQLite archive totals. |
| `search_balloons` | Filter active solar pico balloons by callsign, hardware, mission lens, zone, altitude, or wind forecast error. |
| `get_balloon_detail` | Telemetry, pressure (hPa), ECMWF/GFS vector errors, 48h RK2 advection endpoint, HF listeners, and SQLite history for a callsign. |
| `search_radiosondes` | Search active 24h operational weather radiosondes (Vaisala RS41, Meteomodem M20, iMet-4, Meisei, Changwang). |
| `get_wind_verification_history` | Hourly ECMWF vs. GFS MAE/bias curves (1–168h) and 7-day regional corridor rankings from embedded SQLite WAL. |
| `get_hf_listeners` | Query ~1,900 volunteer wideband HF SDR listeners by callsign, zone, HF band (`40m`–`10m`), or skywave range. |
| `get_jet_stream_point` | Bilinearly interpolate the live global 250 hPa (~10.4 km) ECMWF IFS jet stream at any `(lat, lon)`. |

## Install

- **Claude Code:** `claude mcp add --transport http ambar https://ambarmesh.com/mcp`
- **Hermes:** `hermes mcp add ambar --url https://ambarmesh.com/mcp`
- **Grok:** `grok mcp add ambar --transport http https://ambarmesh.com/mcp`

Docs: `https://ambarmesh.com/mcp/` · Privacy: `https://ambarmesh.com/privacy/` · Contact: `hello@maplore.in`
