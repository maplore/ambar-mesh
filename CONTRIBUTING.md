# Contributing to Ambar Mesh

Thank you for your interest in contributing to **Ambar Mesh** (`Apache-2.0`).
Whether you are a Rust systems engineer, frontend visualization builder,
amateur radio operator, balloon launcher, or atmospheric scientist, we welcome
pull requests, bug reports, and Discussions.

## Repository Layout

- **`crates/ambar-core`** — Pure-Rust domain types, Maidenhead grid math, ISA log-pressure altitude mapping, RK2 drift trajectory propagator, SQLite WAL archive schema, and ECMWF/GFS wind verification engine.
- **`crates/ambar-ingest`** — Single-binary telemetry ingestor polling WSPR Live, SondeHub, and Open-Meteo every 5 minutes (~45 MB RSS).
- **`crates/ambar-mcp`** — Keyless Streamable HTTP MCP server exposing 7 strictly read-only upper-air query tools.
- **`web-app/`** — Live observatory UI built with Svelte 5, TypeScript, Vite 6, MapLibre GL 5, `@totemui/svelte`, WebGL/2D cosmic globe optics, and Web Audio sonification.
- **`web/guide/`** — Standalone Citizen Field Guide (hardware specs, SDR listening setup, CC-licensed launch photography, DIY launch guide).
- **`plugins/ambar-mcp/`** — Config-only MCP plugin manifests (strictly zero executable code).

## High-Impact Areas Open for Contribution

- **Telemetry Decoders & NWP Backends (`crates/`)** — Horus Binary 4FSK, LoRa APRS, WSPR Type 2/3 extensions, DWD ICON / CMC GEM / ERA5 hindcast comparisons, and geopotential altitude refinement.
- **Observatory UX & Accessibility (`web-app/`)** — Keyboard navigation, ARIA labels, custom RX station filters, cross-section instrumentation, and mobile ergonomics.
- **Citizen Field Guide (`web/guide/`)** — Verified open-source pico-balloon tracker specs, regional aviation & amateur radio notes, and CC-licensed flight photography with clear attribution.

## Engineering & Scientific Standards

1. **Zero external database daemon:** Keep `ambar-ingest` and `ambar-mcp` self-contained Rust binaries backed by embedded SQLite WAL (`rusqlite` bundled).
2. **Scientific honesty:** Exclude coarse 4-character grid-only tracks and unverified altitude estimates from headline wind forecast-error benchmarks. Document caveats explicitly in `METHODOLOGY.md`.
3. **Zero layout jump & clean UX:** UI PRs touching `web-app/` must include a screenshot or short recording and preserve zero-shift masthead/sidebar geometry.
4. **Config-only plugins:** Never add executable scripts or binaries inside `plugins/ambar-mcp/`.
5. **Security & privacy:** Never commit secrets, personal callsign coordinates not already on public amateur radio networks, or tracking tokens.

## Local Verification Before Opening a PR

Run the full check suite before submitting:

```bash
./scripts/verify-local.sh
```

This runs:
- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`
- `cd web-app && npm run build` (TypeScript + Svelte 5 + Vite build)
- ES module syntax & JSON/MCP manifest validation

## Pull Request & Release Process

1. Fork the repository and create a descriptive feature branch (`feat/horus-decoder`, `fix/rk2-antimeridian`).
2. Keep PRs focused and fill out the PR checklist.
3. All PRs must pass CI (`rust`, `web-app`, and `manifests`) and maintainer review (`@lmlbits`).
4. We use **Squash and Merge** on `main` and cut SemVer releases (`vX.Y.Z`) with automated Linux `x86_64`/`aarch64` binary builds and `SHA256SUMS`.

## Code of Conduct & License

Participation is governed by our [Code of Conduct](CODE_OF_CONDUCT.md) (`hello@maplore.in`).
By submitting a pull request to Ambar Mesh, you agree that your contributions will be licensed under the **Apache License 2.0** (`LICENSE`).
