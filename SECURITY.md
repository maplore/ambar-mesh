# Security & Data Provenance Policy

## Reporting a Vulnerability

If you discover a security issue in `ambar-core`, `ambar-ingest`, or `ambarmesh.com`, please report it privately to **hello@maplore.in** rather than opening a public GitHub issue.

We aim to acknowledge reports within 48 hours and publish coordinated fixes promptly.

## Security & Supply-Chain Posture

- **Memory & TLS Safety:** `ambar-ingest` is written in Rust using pure-Rust TLS (`reqwest` with `rustls-tls`, zero OpenSSL dependency) and statically bundled SQLite (`rusqlite`).
- **Static Attack Surface:** The web observatory (`web/`) is served as read-only static assets with zero user authentication backend, zero runtime template injection, and zero server-side query execution from browser input.
- **Data Provenance:** Every wind-error metric published in `timeseries.json` is derived deterministically from open WSPR Live, SondeHub, and Open-Meteo ECMWF/GFS feeds using the exact open-source math in `crates/ambar-core`.
