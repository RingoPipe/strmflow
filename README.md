<div align="center">

<img src="docs/assets/banner.svg" alt="StrmFlow Banner" width="100%" />

<p>
  <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.ja.md">日本語</a>
</p>

<p>
  <a href="https://github.com/RingoPipe/strmflow/releases"><img src="https://img.shields.io/github/v/release/RingoPipe/strmflow?style=flat-square&color=059669" alt="Release" /></a>
  <a href="https://github.com/RingoPipe/strmflow/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/RingoPipe/strmflow/ci.yml?branch=main&style=flat-square&label=CI" alt="CI" /></a>
  <a href="https://github.com/RingoPipe/strmflow/actions/workflows/docker.yml"><img src="https://img.shields.io/github/actions/workflow/status/RingoPipe/strmflow/docker.yml?branch=main&style=flat-square&label=Docker%20amd64%2Farm64" alt="Docker" /></a>
  <img src="https://img.shields.io/badge/Rust-1.100%2B-orange?style=flat-square&logo=rust" alt="Rust" />
  <img src="https://img.shields.io/badge/React-18%20%2B%20TypeScript-0284c7?style=flat-square&logo=react" alt="React" />
  <img src="https://img.shields.io/badge/SQLite-WAL%20Embedded-0f766e?style=flat-square&logo=sqlite" alt="SQLite" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-AGPL--3.0-blue?style=flat-square" alt="License: AGPL-3.0" /></a>
</p>

<p>
  A single-binary <strong>Rust + React</strong> cloud drive tree monitor and <code>.strm</code> orchestration engine.<br/>
  Built for large <strong>Google Drive / Shared Drive</strong> and <strong>OpenList</strong> media libraries with real-time Push Webhooks, multi-SA concurrency pools, Emby / Jellyfin + StrmAssistant external subtitle sync, and visual DAG workflows.
</p>

</div>

---

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/dashboard-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/dashboard-light.png" />
    <img src="docs/assets/dashboard-light.png" alt="StrmFlow Dashboard" width="100%" />
  </picture>
  <sub><em>Live Dashboard with Emby library metrics, WebP-cached poster wall, and real-time sync feed (auto-adapts to GitHub light/dark theme)</em></sub>
</div>

---

## Highlights

| Pillar | Capabilities |
| :--- | :--- |
| **Cloud Sources & Multi-SA Pools** | Unified SQLite WAL directory tree for **Google Drive / Shared Drives** and **OpenList** cloud sources (per-drive QPS/jitter rate limiting & 429 retry, connection test, direct metadata download); arbitrary deep subfolder tasks; 4-quadrant move/rename/wash boundary handling; Google OAuth & Service Account pools with least-inflight/failover scheduling, auto concurrency calibration, and GCP SA auto-provisioning. |
| **3-Mode Sync & Metadata Engine** | Full tree alignment & local-mount scan (both with **Dry-Run**), API cursor incremental catch-up (`Changes.List`), and **Google Drive Push Webhooks** with auto-renewal & debouncing. Decoupled 2-phase metadata policies (missing download, conflict resolution, local-only upload/GC) + 5-tier stem-safe orphan cleanup. |
| **Safety Guardrails** | Whole-folder fast delete with sibling-name duplicate checks, delete-threshold circuit breaker (count & ratio) with manual approval queue, protected subtitle guards, and SQLite-backed cloud duplicate detection & merge (trash-recoverable). |
| **Downstream & Visual DAG** | Native **Emby / Jellyfin** dual-trigger refresh & library STRM audit + **StrmAssistant** single-episode/directory external subtitle sync (`0 ffprobe`, Emby only) & optional targeted missing-MediaInfo extraction; **Rclone VFS** & **Alist** cache refresh; Telegram / WeCom / custom Webhooks; drag-and-drop **DAG workflow canvas** (Cron, Webhook, Event triggers) and dual-pane **File Manager**. |

---

## Architecture

```mermaid
flowchart LR
    subgraph Cloud["Cloud Sources (Google Drive / OpenList)"]
        GD_API["Drive API v3<br/>(OAuth / SA Pool)"]
        GD_PUSH["Push Webhook<br/>(Auto-Renew + Debounce)"]
        OL_API["OpenList API<br/>(QPS/Jitter + Direct Meta)"]
    end

    subgraph Core["StrmFlow Single Binary (Rust + Embedded React UI)"]
        TREE["SQLite WAL<br/>Directory Tree & Cursors"]
        SYNC["STRM & Dual-Phase<br/>Metadata Engine"]
        GUARD["Circuit Breaker &<br/>Duplicate Guard"]
        DAG["Visual DAG Workflows<br/>& File Manager"]
        CACHE["WebP Poster LRU &<br/>Snapshot Cache"]
    end

    subgraph Downstream["Media Servers & Notifications"]
        EMBY["Emby / Jellyfin + StrmAssistant<br/>(Refresh & 0-ffprobe Subtitles)"]
        RCLONE["Rclone VFS / Alist<br/>Cache Refresh"]
        NOTIFY["Telegram / WeCom /<br/>Custom Webhooks"]
    end

    GD_API --> TREE
    GD_PUSH --> TREE
    OL_API --> TREE
    TREE --> SYNC
    SYNC --> GUARD
    GUARD --> EMBY
    GUARD --> RCLONE
    GUARD --> NOTIFY
    DAG --> TREE
    DAG --> SYNC
    EMBY --> CACHE
```

---

## Interface Gallery

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/assets/drives-panel.png" alt="Drives and SA Pool" />
      <br/><sub><b>Drives &amp; Directory Tree</b> — Push Watch status, 50-SA pool binding, auto concurrency</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/assets/tasks-panel.png" alt="STRM Sync Tasks" />
      <br/><sub><b>STRM Sync Tasks</b> — Local &amp; 302 cloud link modes, Dry-Run, async background jobs</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="docs/assets/workflow-dag.png" alt="Visual DAG Workflow Canvas" />
      <br/><sub><b>Visual DAG Workflows</b> — Cron / Webhook / Event pipelines with branching &amp; retries</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/assets/emby-force-refresh.png" alt="Emby & StrmAssistant Force Refresh" />
      <br/><sub><b>Emby &amp; StrmAssistant Workbench</b> — Path-targeted subtitle sync (0 ffprobe) &amp; metadata refresh</sub>
    </td>
  </tr>
</table>

---

## Quick Start

### Option 1: Docker / Docker Compose (Recommended for NAS / VPS)

Multi-architecture images (`linux/amd64` and `linux/arm64`) are published to **GHCR** (`ghcr.io/ringopipe/strmflow`) and **Docker Hub** (`ringopipe/strmflow`):

| Channel | Tags | Description |
| :--- | :--- | :--- |
| **Stable** | `:latest`, `:0.3.3`, `:0.3` | Tagged releases from `main` (recommended for production) |
| **Testing** | `:dev`, `:dev-<sha>` | Rolling preview builds from `dev` after CI passes |

```yaml
services:
  strmflow:
    image: ghcr.io/ringopipe/strmflow:latest
    container_name: strmflow
    restart: unless-stopped
    stop_grace_period: 30s
    security_opt:
      - no-new-privileges:true
    logging:
      driver: json-file
      options:
        max-size: "10m"
        max-file: "3"
    ports:
      - "8686:8686"
    environment:
      - TZ=Asia/Shanghai
      - PUID=1000
      - PGID=1000
      - STRMFLOW_LISTEN=0.0.0.0:8686
      - STRMFLOW_DATA_DIR=/app/data
      - STRMFLOW_ALLOWED_LOCAL_ROOTS=/Media
    volumes:
      - ./data:/app/data
      - /Media:/Media
```

Or launch directly with `docker run`:

```bash
docker run -d \
  --name strmflow \
  --restart unless-stopped \
  --stop-timeout 30 \
  --security-opt no-new-privileges:true \
  -p 8686:8686 \
  -e TZ=Asia/Shanghai \
  -e STRMFLOW_LISTEN=0.0.0.0:8686 \
  -e STRMFLOW_DATA_DIR=/app/data \
  -v $(pwd)/data:/app/data \
  -v /Media:/Media \
  ghcr.io/ringopipe/strmflow:latest
```

Then open `http://<server-ip>:8686` in your browser. See [docker-compose.yml](docker-compose.yml) (which includes the built-in `--healthcheck` probe and optional mounts) and [USAGE.md](USAGE.md) for the complete environment variable matrix (`PUID`/`PGID`, `UMASK`, `STRMFLOW_ADMIN_PASSWORD`, `STRMFLOW_METRICS_*`, `STRMFLOW_BLOCK_PRIVATE_OUTBOUND`, etc.).

### Option 2: Prebuilt Single Binary (Linux / Windows / macOS)

Download the archive for your platform (`linux-amd64`, `linux-arm64`, `windows-amd64`, `macos-arm64`, `macos-amd64`) and `SHA256SUMS.txt` from [GitHub Releases](https://github.com/RingoPipe/strmflow/releases) (frontend assets and SQLite are statically embedded — zero external runtime dependencies):

```bash
# Linux / macOS
chmod +x ./strmflow
./strmflow --listen 0.0.0.0:8686 --data-dir ./data --log-level info
```

```powershell
# Windows x86_64 PowerShell (defaults to 127.0.0.1:8686 unless --listen is specified)
.\strmflow.exe --listen 0.0.0.0:8686 --data-dir .\data --log-level info
```

### Option 3: Build from Source

```bash
# 1. Build embedded React frontend (uses pnpm + web/pnpm-lock.yaml)
cd web && corepack enable && pnpm install --frozen-lockfile && pnpm run build && cd ..

# 2. Run frontend coverage & E2E tests (matching CI)
pnpm --dir web run test:coverage
pnpm --dir web run test:e2e

# 3. Build Rust release binary (LTO + bundled SQLite)
cargo build --release --locked
```

Helper scripts are also provided: `./build.sh` (Linux / macOS) and `.\build.ps1` (Windows PowerShell).

---

## Observability & Security

- **Health, Request Tracing & Status**: `GET /healthz` (liveness) and `GET /readyz` (SQLite health & graceful shutdown draining); containers run `strmflow --healthcheck` out of the box. Every HTTP response validates and echoes `X-Request-Id`, and `GET /api/system/status` reports async disk log health via `dropped_log_events` and `disk_log_write_errors`.
- **Prometheus Metrics**: `GET /metrics` (loopback-restricted by default, optional `STRMFLOW_METRICS_TOKEN`) covering HTTP (`strmflow_http_*`), Google Drive API (`strmflow_gdrive_*`), sync & workflow runs (`strmflow_sync_*`, `strmflow_workflow_*`), background reliability & watch renewals (`strmflow_background_*`, `strmflow_watch_renewals_total`), async disk logs (`strmflow_log_*`: `strmflow_log_dropped_events_total`, `strmflow_log_write_errors_total`), integrations (`strmflow_integration_*`), active jobs, circuit breaker & oversized-metadata guardrails (`strmflow_active_jobs`, `strmflow_pending_*`, `strmflow_circuit_breaker_triggers_total`, `strmflow_oversized_meta_*`), SSE (`strmflow_sse_*`), notifications (`strmflow_notify_*`), self-updater (`strmflow_updater_*`), archive streaming (`strmflow_archive_*`), SQLite WAL & DB health (`strmflow_sqlite_*`, `strmflow_db_*`), and process uptime (`strmflow_process_uptime_seconds`).
- **Security Hardening**:
  - PBKDF2-HMAC-SHA256 password hashing, `HttpOnly; SameSite=Lax` session cookies, CSRF origin enforcement, and per-IP login rate limiting.
  - Constant-time token verification (`subtle`), redacted secret API responses with origin-bound secret preservation, and outbound SSRF protection (`STRMFLOW_BLOCK_PRIVATE_OUTBOUND` + allowlist).
  - Non-root container execution (`PUID`/`PGID` privilege drop via `docker-entrypoint.sh`, aligning ownership and checking writability for `/app/data`, `/app/logs`, and `/Media` before dropping privileges), confined local filesystem root validation, and safe symlink handling.

---

## Branching & Contributing

- **`main`**: Stable release branch (tagged releases `v*` publish multi-arch Docker images and binaries automatically).
- **`dev`**: Default integration & development branch for all feature work and pull requests.
- Please target **`dev`** for PRs and follow [CONTRIBUTING.md](CONTRIBUTING.md) (Conventional Commits + comment style checks).

---

## License

Licensed under the [GNU Affero General Public License v3.0 (AGPL-3.0)](LICENSE).
