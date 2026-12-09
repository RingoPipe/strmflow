# =============================================================================
# Stage 1: Build SaaS Frontend (Node 22 + Vite + Tailwind)
# =============================================================================
FROM node:22-alpine AS web-builder
WORKDIR /build/web
COPY web/package.json ./
RUN npm install --no-audit --no-fund
COPY web/ ./
RUN npm run build

# =============================================================================
# Stage 2: Build Single-Binary Rust Backend with Embedded UI (`rust-embed`)
# =============================================================================
FROM rust:bookworm AS rust-builder
WORKDIR /build
COPY Cargo.toml ./
COPY vendor ./vendor
COPY src ./src
COPY --from=web-builder /build/web/dist ./web/dist
RUN cargo build --release

# =============================================================================
# Stage 3: Minimal Production Runtime (< 35MB Debian Slim + CA Certs)
# =============================================================================
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates tzdata \
    && rm -rf /var/lib/apt/lists/*

# Optional: set STRMFLOW_ALLOWED_LOCAL_ROOTS (comma-separated, e.g. /Media,/mnt/rclone)
# to restrict local file manager & sync task roots to an explicit operator allowlist.
ENV TZ=Asia/Shanghai \
    STRMFLOW_LISTEN=0.0.0.0:8686 \
    STRMFLOW_DATA_DIR=/app/data \
    STRMFLOW_LOG_LEVEL=info

WORKDIR /app
COPY --from=rust-builder /build/target/release/strmflow /usr/local/bin/strmflow

VOLUME ["/app/data", "/Media"]
EXPOSE 8686

ENTRYPOINT ["/usr/local/bin/strmflow"]
