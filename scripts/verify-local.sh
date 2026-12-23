#!/usr/bin/env bash
# Portable verification script for local development and CI
set -euo pipefail

echo "1/4 Checking Rust formatting..."
cargo fmt --all -- --check

echo "2/4 Running strict Clippy lints..."
cargo clippy --workspace --all-targets -- -D warnings

echo "3/4 Running Rust workspace unit tests..."
cargo test --workspace

echo "4/4 Checking frontend ES module syntax..."
if command -v node >/dev/null 2>&1; then
  for js in web/js/*.js; do
    node --input-type=module --check < "$js"
  done
  echo "All frontend ES modules valid."
else
  echo "Skipping JS syntax check (node not installed)."
fi

echo "ALL LOCAL CHECKS PASSED."
