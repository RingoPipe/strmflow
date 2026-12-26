<div align="center">

<img src="docs/assets/banner.svg" alt="StrmFlow Banner" width="100%" />

<p>
  <a href="README.md">English</a> · <strong>简体中文</strong> · <a href="README.ja.md">日本語</a>
</p>

<p>
  <a href="https://github.com/RingoPipe/strmflow/releases"><img src="https://img.shields.io/github/v/release/RingoPipe/strmflow?style=flat-square&color=059669" alt="Release" /></a>
  <a href="https://github.com/RingoPipe/strmflow/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/RingoPipe/strmflow/ci.yml?branch=main&style=flat-square&label=CI" alt="CI" /></a>
  <a href="https://github.com/RingoPipe/strmflow/actions/workflows/docker.yml"><img src="https://img.shields.io/github/actions/workflow/status/RingoPipe/strmflow/docker.yml?branch=main&style=flat-square&label=Docker%20amd64%2Farm64" alt="Docker" /></a>
  <img src="https://img.shields.io/badge/Rust-1.100%2B-orange?style=flat-square&logo=rust" alt="Rust" />
  <img src="https://img.shields.io/badge/React-18%20%2B%20TypeScript-0284c7?style=flat-square&logo=react" alt="React" />
  <img src="https://img.shields.io/badge/SQLite-WAL%20%E5%86%85%E5%B5%8C-0f766e?style=flat-square&logo=sqlite" alt="SQLite" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-AGPL--3.0-blue?style=flat-square" alt="License: AGPL-3.0" /></a>
</p>

<p>
  基于 <strong>Rust + React</strong> 构建的高性能<strong>云盘目录树增量监控与 <code>.strm</code> 编排引擎</strong>。<br/>
  单文件内嵌前后端与 SQLite WAL 索引，零外部运行依赖；原生支持 <strong>Google Drive / 共享网盘</strong>与 <strong>OpenList</strong> 云源、实时 Push Webhook、多 SA 并发号池、Emby / Jellyfin + 神医助手外挂字幕零 <code>ffprobe</code> 同步与可视化 DAG 工作流。
</p>

</div>

---

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/dashboard-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/dashboard-light.png" />
    <img src="docs/assets/dashboard-light.png" alt="StrmFlow 仪表盘" width="100%" />
  </picture>
  <sub><em>仪表盘总览：Emby 媒体库统计、WebP 缓存海报墙与实时同步动态（自动适配 GitHub 深/浅色主题）</em></sub>
</div>

---

## 核心特性

| 模块 | 能力说明 |
| :--- | :--- |
| **多云源底座与号池调度** | 统一维护 **Google Drive / 共享盘** 与 **OpenList** 云源的本地 SQLite WAL 目录树（OpenList 支持单盘 QPS/抖动限流、429 重试、连通性测试与直连元数据下载）；支持任意深层子文件夹分流监控与**四象限出入边界**（移入级联展开、移出整目录清理、改名与洗版刷新）；Google Drive 支持 OAuth / SA 并发号池、最小并发/故障转移调度、自动并发探顶与 GCP 全自动 SA 签发。 |
| **三模式同步与双阶段元数据** | 支持全量拉树对齐 / 扫本地挂载（均支持 **Dry-Run 演练预览**）、API 游标增量追赶（`Changes.List`）与 **GD Push Webhook 实时推送**（通道自动续期 + 防抖聚合）。视频存活期解耦缺失下载、冲突策略与本地单边策略；消亡期按文件名茎边界执行 5 层级多版本配对孤儿清理。 |
| **企业级防误删安全护栏** | 整目录快速删除前校验同名兄弟目录、本地受保护字幕与**删除阈值安全熔断**（按数量/比例触发人工审批队列）；内置基于本地索引的云盘重名检测与合并整合（全部移入 Google Drive 回收站，30 天可恢复）。 |
| **下游媒体联动与可视化编排** | **Emby / Jellyfin** 双触发刷新与媒体库 STRM 巡检工作台 + **神医助手（StrmAssistant）**单集/目录外挂字幕精准同步（**0 `ffprobe`**，仅 Emby）及可选单集缺失媒体信息补提；**Rclone VFS** 与 **Alist** 缓存联动；Telegram / 企业微信 / 自定义 Webhook 通知；拖拽式 **DAG 工作流画布**与多介质**文件管理**。 |

---

## 系统架构

```mermaid
flowchart LR
    subgraph Cloud["云盘源 (Google Drive / OpenList)"]
        GD_API["Drive API v3<br/>(OAuth / SA 并发号池)"]
        GD_PUSH["Push Webhook<br/>(自动续期 + 防抖聚合)"]
        OL_API["OpenList API<br/>(QPS/抖动限流 + 元数据直下)"]
    end

    subgraph Core["StrmFlow 单文件核心 (Rust + 内嵌 React 控制台)"]
        TREE["SQLite WAL<br/>本地目录树与游标"]
        SYNC["STRM 与双阶段<br/>元数据同步引擎"]
        GUARD["安全熔断审批 &<br/>重名防误删校验"]
        DAG["DAG 工作流编排<br/>& 多介质文件管理"]
        CACHE["WebP 海报 LRU &<br/>仪表盘快照缓存"]
    end

    subgraph Downstream["媒体服务器与下游通知"]
        EMBY["Emby / Jellyfin + 神医助手<br/>(刷库 & 0-ffprobe 外挂字幕)"]
        RCLONE["Rclone VFS / Alist<br/>缓存联动刷新"]
        NOTIFY["Telegram / 企业微信 /<br/>自定义 Webhook"]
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

## 界面预览

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/assets/drives-panel.png" alt="网盘与目录树" />
      <br/><sub><b>网盘与目录树</b> — Push 实时监听、50 SA 号池绑定与自动并发探顶</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/assets/tasks-panel.png" alt="STRM 同步任务" />
      <br/><sub><b>STRM 同步任务</b> — 本地路径 / 302 直链双模式、Dry-Run 演练与后台异步任务</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="docs/assets/workflow-dag.png" alt="可视化 DAG 工作流编排" />
      <br/><sub><b>可视化 DAG 工作流</b> — Cron / Webhook / 事件触发，自由串联同步、刷库与通知</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/assets/emby-force-refresh.png" alt="Emby 与神医外挂字幕工作台" />
      <br/><sub><b>Emby &amp; 神医精准同步台</b> — 单集/目录外挂字幕刷新（0 ffprobe）与定向媒体信息补提</sub>
    </td>
  </tr>
</table>

---

## 快速部署

### 方式一：Docker / Docker Compose（推荐用于 NAS / 飞牛 / 群晖 / Unraid / VPS）

官方自动构建 `linux/amd64` 与 `linux/arm64` 双架构镜像，同步发布至 **GHCR**（`ghcr.io/ringopipe/strmflow`）与 **Docker Hub**（`ringopipe/strmflow`）：

| 通道 | 标签 | 说明 |
| :--- | :--- | :--- |
| **稳定版** | `:latest`、`:0.3.3`、`:0.3` | 来自 `main` 正式发版 Tag（生产推荐） |
| **测试版** | `:dev`、`:dev-<sha>` | 来自 `dev` 分支通过全量 CI 后的最新预览构建 |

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

或使用 `docker run` 一键启动：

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

启动后访问 `http://<服务器IP>:8686` 即可进入控制台。完整编排模板（含内置 `--healthcheck` 探针与可选挂载项）请参阅 [docker-compose.yml](docker-compose.yml)，更多环境变量（`PUID`/`PGID`、`UMASK`、`STRMFLOW_ADMIN_PASSWORD`、`STRMFLOW_METRICS_*`、`STRMFLOW_BLOCK_PRIVATE_OUTBOUND` 等）请参阅 [USAGE.md](USAGE.md)。

### 方式二：单文件二进制直接运行（Linux / Windows / macOS）

前往 [GitHub Releases](https://github.com/RingoPipe/strmflow/releases) 下载对应平台压缩包（`linux-amd64`、`linux-arm64`、`windows-amd64`、`macos-arm64`、`macos-amd64`）及 `SHA256SUMS.txt`（已静态内嵌前端资源与 SQLite，开箱即用）：

```bash
# Linux / macOS
chmod +x ./strmflow
./strmflow --listen 0.0.0.0:8686 --data-dir ./data --log-level info
```

```powershell
# Windows PowerShell（默认监听 127.0.0.1:8686，远程访问请显式传入 --listen）
.\strmflow.exe --listen 0.0.0.0:8686 --data-dir .\data --log-level info
```

### 方式三：从源码编译

```bash
# 1. 构建前端静态产物（使用 pnpm 与 web/pnpm-lock.yaml）
cd web && corepack enable && pnpm install --frozen-lockfile && pnpm run build && cd ..

# 2. 运行前端覆盖率与 E2E 测试（与 CI 一致）
pnpm --dir web run test:coverage
pnpm --dir web run test:e2e

# 3. 编译 Rust Release 单文件（已开启 LTO 与内嵌 SQLite）
cargo build --release --locked
```

也可直接运行根目录构建脚本：`./build.sh`（Linux / macOS）或 `.\build.ps1`（Windows PowerShell）。

---

## 可观测性与安全加固

- **健康探针、链路追踪与状态**：`GET /healthz`（存活）与 `GET /readyz`（SQLite 状态与优雅停机排空），容器内置 `strmflow --healthcheck` 自动健康检查；所有响应均校验并回传 `X-Request-Id`，`GET /api/system/status` 暴露异步磁盘日志健康字段 `dropped_log_events` 与 `disk_log_write_errors`。
- **Prometheus 指标**：`GET /metrics`（默认仅限本机回环抓取，可配置 `STRMFLOW_METRICS_TOKEN`），涵盖 HTTP（`strmflow_http_*`）、Google Drive API（`strmflow_gdrive_*`）、同步与工作流（`strmflow_sync_*`、`strmflow_workflow_*`）、后台任务与 Push 续期（`strmflow_background_*`、`strmflow_watch_renewals_total`）、异步磁盘日志（`strmflow_log_*`：`strmflow_log_dropped_events_total`、`strmflow_log_write_errors_total`）、下游集成（`strmflow_integration_*`）、活跃任务、熔断器与超大元数据护栏（`strmflow_active_jobs`、`strmflow_pending_*`、`strmflow_circuit_breaker_triggers_total`、`strmflow_oversized_meta_*`）、SSE（`strmflow_sse_*`）、通知队列（`strmflow_notify_*`）、自更新（`strmflow_updater_*`）、归档下载（`strmflow_archive_*`）、SQLite WAL 与数据库健康（`strmflow_sqlite_*`、`strmflow_db_*`）以及进程运行时长（`strmflow_process_uptime_seconds`）。
- **纵深安全防御**：
  - PBKDF2-HMAC-SHA256 密码哈希、`HttpOnly; SameSite=Lax` 会话 Cookie、CSRF 同源拦截与按 IP 登录限流。
  - 常量时间令牌校验、配置接口敏感字段脱敏 + 同源密文回填、出站 SSRF 防护（`STRMFLOW_BLOCK_PRIVATE_OUTBOUND` + 白名单）。
  - 容器默认非 root 降权运行（`PUID`/`PGID`，由 `docker-entrypoint.sh` 对齐并校验 `/app/data`、`/app/logs` 与 `/Media` 的属主与写权限）、本地允许根目录边界校验与安全软链接隔离。

---

## 分支规范与贡献指南

- **`main`**：稳定发布分支，仅合并经 `dev` 验证通过的版本并打 `v*` Tag 自动触发五平台二进制（`linux-amd64`、`linux-arm64`、`windows-amd64`、`macos-arm64`、`macos-amd64`）与双架构 Docker 发布。
- **`dev`**：默认开发与测试分支，所有功能开发与 Pull Request 请统一提交至 **`dev`**，并遵循 [CONTRIBUTING.md](CONTRIBUTING.md) 中的 Conventional Commits 与注释规范。

---

## 开源协议

本项目基于 [GNU Affero General Public License v3.0 (AGPL-3.0)](LICENSE) 协议开源。
