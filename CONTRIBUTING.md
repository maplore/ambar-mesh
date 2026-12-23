# Contributing to Ambar Mesh

Thank you for your interest in contributing to **Ambar Mesh** (`Apache-2.0`).

## Areas Open for Contribution

- **`crates/ambar-core` & `crates/ambar-ingest`** — Additional telemetry decoders (Horus Binary, LoRa APRS, new WSPR Type 2/3 encodings), additional NWP forecast backends (ICON, GEM, ERA5 hindcasts), geopotential altitude refinement, and benchmark tests.
- **`web/` Observatory UI** — Zero-build ES module improvements to the 3D globe optics, vertical cross-section instrument, accessibility, keyboard shortcuts, and mobile ergonomics.
- **Citizen Field Guide (`web/index.html`)** — Verified open-source pico-balloon hardware specs, regional aviation/radio licensing notes, and CC-licensed flight photography with proper attribution.

## Engineering Standards

1. **Zero external database daemon:** Keep `ambar-ingest` a single self-contained Rust binary with embedded SQLite WAL (`rusqlite` bundled).
2. **Zero frontend build step:** Keep `web/js/*.js` pure native ES modules with no npm/webpack toolchain required.
3. **Scientific honesty:** Never include coarse 4-character grid-only tracks or unverified altitude estimates in headline forecast-error benchmarks.
4. **Verify locally before opening a PR:**

```bash
./scripts/verify-local.sh
```

This runs `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `node --input-type=module --check` on every frontend ES module.

## License

By submitting a pull request to Ambar Mesh, you agree that your contributions will be licensed under the **Apache License 2.0** (`LICENSE`).
