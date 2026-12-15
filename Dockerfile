# syntax=docker/dockerfile:1

# =============================================================================
# Stage 1: Build SaaS Frontend (Node 22 + pnpm + Vite + Tailwind)
# =============================================================================
FROM --platform=$BUILDPLATFORM node:22-alpine AS web-builder
WORKDIR /build/web
RUN corepack enable && corepack prepare pnpm@10.12.1 --activate
COPY web/package.json web/pnpm-lock.yaml web/pnpm-workspace.yaml ./
RUN --mount=type=cache,id=pnpm-store,target=/pnpm/store \
    pnpm install --frozen-lockfile --store-dir=/pnpm/store
COPY web/ ./
RUN pnpm run build

# =============================================================================
# Stage 2: Build Single-Binary Rust Backend with Embedded UI (`rust-embed`)
# =============================================================================
FROM rust:1.100.1-bookworm AS rust-builder
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY vendor ./vendor

# Pre-compile third-party crates and bundled SQLite into an image layer so
# GitHub Actions (type=gha,mode=max) reuses compiled dependencies across runs
RUN --mount=type=cache,id=cargo-registry,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=cargo-git,target=/usr/local/cargo/git,sharing=locked \
    mkdir -p src \
    && printf '' > src/lib.rs \
    && printf 'fn main() {}\n' > src/main.rs \
    && cargo build --release --locked \
    && rm -rf src \
        /build/target/release/strmflow \
        /build/target/release/strmflow.d \
        /build/target/release/libstrmflow* \
        /build/target/release/deps/strmflow* \
        /build/target/release/deps/libstrmflow* \
        /build/target/release/.fingerprint/strmflow-*

COPY build.rs ./
COPY src ./src
COPY --from=web-builder /build/web/dist ./web/dist

ARG STRMFLOW_BUILD_COMMIT=unknown
ARG STRMFLOW_BUILD_CHANNEL=stable
ENV STRMFLOW_BUILD_COMMIT=${STRMFLOW_BUILD_COMMIT} \
    STRMFLOW_BUILD_CHANNEL=${STRMFLOW_BUILD_CHANNEL}

RUN --mount=type=cache,id=cargo-registry,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=cargo-git,target=/usr/local/cargo/git,sharing=locked \
    touch src/lib.rs src/main.rs \
    && cargo build --release --locked \
    && cp /build/target/release/strmflow /build/strmflow \
    && rm -rf /build/target

# =============================================================================
# Stage 3: Production Runtime (~150MB Debian Bookworm Slim + CA Certs & TZData)
# =============================================================================
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates tzdata \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 1000 strmflow \
    && useradd --uid 1000 --gid 1000 --no-create-home --home-dir /app --shell /usr/sbin/nologin strmflow \
    && mkdir -p /app/data /app/logs /Media \
    && chown -R strmflow:strmflow /app /Media

# Optional: set STRMFLOW_ALLOWED_LOCAL_ROOTS (comma-separated, e.g. /Media,/mnt/rclone)
# to restrict local file manager & sync task roots to an explicit operator allowlist.
ENV TZ=Asia/Shanghai \
    STRMFLOW_LISTEN=0.0.0.0:8686 \
    STRMFLOW_DATA_DIR=/app/data \
    STRMFLOW_LOG_FORMAT=text
# Optional log level runtime override (unset by default so persisted SQLite LoggingConfig.log_level takes effect):
# STRMFLOW_LOG_LEVEL (trace | debug | info | warn | error | quiet)
# Optional Prometheus /metrics runtime overrides (unset by default so persisted ServerConfig takes effect):
# STRMFLOW_METRICS_ENABLED, STRMFLOW_METRICS_LOOPBACK_ONLY, STRMFLOW_METRICS_TOKEN
# Optional first-run admin password (unset by default so a random password is generated and logged once on initial DB setup):
# STRMFLOW_ADMIN_PASSWORD
# Optional outbound SSRF protection overrides (unset by default so persisted ServerConfig takes effect):
# STRMFLOW_BLOCK_PRIVATE_OUTBOUND, STRMFLOW_OUTBOUND_ALLOWLIST
# Optional container runtime user/group IDs handled by docker-entrypoint.sh (unset by default to auto-drop to 1000:1000 when mounts are writable):
# PUID, PGID
# Optional in-panel self-update runtime overrides (unset by default: auto-detects /var/run/docker.sock and tracks RingoPipe/strmflow):
# STRMFLOW_DOCKER_SOCKET, STRMFLOW_UPDATE_REPO, STRMFLOW_BUILD_COMMIT, STRMFLOW_BUILD_CHANNEL

WORKDIR /app
COPY --from=rust-builder /build/strmflow /usr/local/bin/strmflow
COPY --chmod=755 docker-entrypoint.sh /usr/local/bin/docker-entrypoint.sh

VOLUME ["/app/data", "/Media"]
EXPOSE 8686

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD ["/usr/local/bin/strmflow", "--healthcheck"]

ENTRYPOINT ["/usr/local/bin/docker-entrypoint.sh"]
CMD ["/usr/local/bin/strmflow"]
