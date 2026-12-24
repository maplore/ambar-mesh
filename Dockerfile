# syntax=docker/dockerfile:1

FROM rust:1.88-slim-bookworm AS builder
WORKDIR /build

RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends \
    pkg-config ca-certificates \
    && rm -rf /var/lib/apt/lists/*

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

RUN cargo build --release --bin ambar-ingest --bin ambar-mcp

FROM debian:bookworm-slim AS runtime
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends \
    ca-certificates tzdata \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --create-home ambar

COPY --from=builder /build/target/release/ambar-ingest /usr/local/bin/ambar-ingest
COPY --from=builder /build/target/release/ambar-mcp /usr/local/bin/ambar-mcp

USER ambar
WORKDIR /var/lib/ambar
VOLUME ["/var/lib/ambar"]
EXPOSE 8964

# Default: start keyless read-only MCP server (override entrypoint/cmd to run `ambar-ingest run ...`)
ENTRYPOINT ["/usr/local/bin/ambar-mcp"]
CMD ["--bind", "0.0.0.0:8964", "--data-dir", "/var/lib/ambar/data", "--archive-dir", "/var/lib/ambar/archive"]
