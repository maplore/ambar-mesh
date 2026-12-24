# Changelog

All notable changes to **Ambar Mesh** are documented in this file.
This project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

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
