#!/usr/bin/env bash
# Portable verification script for local development and CI
set -euo pipefail

echo "1/5 Checking Rust formatting..."
cargo fmt --all -- --check

echo "2/5 Running strict Clippy lints..."
cargo clippy --workspace --all-targets -- -D warnings

echo "3/5 Running Rust workspace unit tests..."
cargo test --workspace

echo "4/5 Building Svelte 5 web-app (if node/npm installed)..."
if command -v npm >/dev/null 2>&1 && [ -f web-app/package.json ]; then
  (
    cd web-app
    if [ ! -d node_modules ]; then
      npm ci --no-audit --no-fund
    fi
    npm run build
  )
else
  echo "Skipping web-app build (npm not installed)."
fi

echo "5/5 Validating standalone ES modules & JSON manifests..."
if command -v node >/dev/null 2>&1; then
  for js in web/js/*.js; do
    node --input-type=module --check < "$js"
  done
fi
python3 -c '
import glob, json
paths = ["web/site-config.json", "web/.well-known/mcp.json"] + glob.glob("plugins/**/*.json", recursive=True)
for p in paths:
    json.load(open(p))
print(f"Validated {len(paths)} JSON manifests.")
'

echo "ALL LOCAL CHECKS PASSED."
