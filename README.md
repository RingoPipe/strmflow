# StrmFlow (v0.1.0)

**StrmFlow** 是使用 **Rust + React** 构建的 **云盘目录树增量监控与 `.strm` 生成引擎**，单文件内嵌前后端与 SQLite WAL 目录树存储，无需外部运行时依赖。

> **版本说明**：以 `Cargo.toml` 中的 `version`（当前为 `0.1.0`）作为权威版本号来源；前端侧边栏徽章（`web/src/components/shell/AppNavigation.tsx`）当前显示 `v0.2.0` 仅作界面标识。

---

## 核心特性

1. **共享网盘底座 + 任意深层子文件夹监控**
   - 同一共享盘在本地仅维护一份 SQLite 目录树与 `StartPageToken`，多任务可按子目录（或整盘）共享同一索引分流处理。
   - 完整处理子文件夹监控下的 **四象限出入边界**（库外→库外、库外→库内级联展开、库内→库外整目录合并删除、库内→库内改名与同名洗版刷新）。
2. **三大同步与监控机制**
   - **全量同步**：支持 `API 目录树对齐` 与 `本地挂载目录遍历` 双模式（均支持 **演练预览 (Dry-Run)**）。
   - **API 游标增量追赶 (`Changes.List`)**：无公网 IP 环境可按分钟级定时轮询，按游标增量拉取增删改变更。
   - **GD Push Webhook 实时推送**：支持通道自动续期与防抖聚合，并配合低频兜底巡检补齐遗漏变更。
3. **双阶段元数据管理（3 开关真值表 + 5 层级多版本配对回收）**
   - **视频存活期**：解耦 `缺失下载`、`两边冲突策略（网盘覆盖 / 保留本地 / 本地回传 / 按时间最新）` 与 `本地单边多出策略（删本地 / 保留本地 / 仅跟随网盘明确删除事件 / 自动按白名单上传回传网盘）`。
   - **视频消亡期**：严格按文件名茎边界（防 `E01` 误杀 `E010`）执行单版本专属清理、多版本共享前缀引用计数清理、季/剧集公共资产级联回收。
4. **整目录合并删除 + 同名重复保护 + 删除阈值安全熔断**
   - 网盘删除整个文件夹时，经 **无同名存活兄弟文件夹校验、删除阈值校验、无本地未托管/受保护文件校验** 后直接执行整目录移除（`remove_dir_all`），并向 Rclone / Emby / 下游 Webhook 聚合投递 **单条文件夹级事件**。
5. **下游媒体与缓存联动 + Emby 手动刷新台**
   - Emby 支持 STRM 与元数据双触发刷新，并提供**无需生成任何 STRM 即可随时按路径反查 `ItemId` 强刷封面/NFO** 的独立工作台；
   - 支持 Rclone VFS 真同步刷新、Alist 302 目录缓存联动刷新、以及带 HMAC 签名或兼容 CloudDrive2 模板的通用下游 Webhook。
6. **多介质文件管理（`文件管理`）**
   - 统一浏览与管理本地媒体根目录、挂载目录与已接入的 Google Drive，支持预览/在线编辑、批量重命名（预览后执行）、**网盘 ↔ 本地 STRM 对照**（补齐缺失与清理孤儿）、**本地目录整理**及单目录快捷同步/刷新。
7. **可视化 DAG 与定时工作流编排（`工作流编排`）**
   - 提供拖拽式 DAG 画布与内置模板，支持 **手动触发、5 段 Cron 定时触发、外部 Webhook 触发（支持 `?token=` / `X-Workflow-Token` 鉴权与 `?async=true` 异步执行）与内部事件触发**，自由串联全量拉树、增量拉取（`drive_incremental`）、任务同步、重名体检、条件分支、延时、分支汇合、Rclone 刷新、Emby 刷新（`emby_refresh`）、消息通知与自定义 HTTP 请求（`http_request`）。
8. **账号池与多账号并发调度（`号池与调度`）**
   - 将多个 OAuth / Service Account 账号编组为号池，支持 **最小并发 + 健康度优先 / 轮询分发 / 主备故障转移** 调度，内置号池测试、健康状态重置、共享盘角色探测与本地只读保护锁。
9. **服务账号导入与 GCP 全自动 SA 签发（`批量导入 SA` / `全自动 SA 向导`）**
   - 支持批量导入已有 Service Account JSON 凭证，或通过 GCP 官方 REST API 自动创建/签发 SA、按域名组织群组 / 免费 Google 群组 / 管理员直加共享盘批量授权并归入号池，同时支持 Dry-Run 预览与回收清理。
10. **网盘重名检测与批量整合去重（`重名检测与整合`）**
    - 基于本地 SQLite 目录树快速扫描同目录重名文件/目录与 `0B` 空文件，支持先 **Dry-Run 预览** 再执行同名目录合并、MD5 一致去重、体积保留策略及空文件夹二次校验清理（全部移入 Google Drive 回收站，30 天可恢复）。

---

## 部署方式一：单文件二进制直接运行（Windows / Linux / macOS）

### 1. 编译单文件发布包（前端资源自动内嵌进二进制）
```bash
# 1) 构建前端静态产物（使用 pnpm 与 web/pnpm-lock.yaml）
cd web && corepack enable && pnpm install --frozen-lockfile && pnpm run build && cd ..

# 2) 编译 Rust Release 单文件（已开启 LTO 与符号裁剪）
cargo build --release --locked
```
也可直接运行内置构建脚本：Linux / macOS 使用 `./build.sh`，Windows（PowerShell）使用 `.\build.ps1`（自动检测 Visual Studio MSVC 环境并执行前端构建、测试与 `cargo build --release --locked`）。若在 Windows 上使用外部静态 SQLite 链接，请配置 `SQLITE3_LIB_DIR`、`SQLITE3_INCLUDE_DIR`、`SQLITE3_STATIC=1` 与 `SQLITE3_NO_PKG_CONFIG=1`。

编译产物：
- Windows：`target\release\strmflow.exe`
- Linux：`target/release/strmflow`

### 2. 启动运行
```powershell
# Windows PowerShell 启动（默认仅监听 127.0.0.1:8686；如需局域网/远程访问请显式传入 --listen 0.0.0.0:8686）
.\strmflow.exe --listen 0.0.0.0:8686 --data-dir .\data --log-level info
```

Linux `systemd` 守护进程示例（`/etc/systemd/system/strmflow.service`）：
```ini
[Unit]
Description=StrmFlow Cloud Tree Monitor & STRM Engine
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=root
WorkingDirectory=/opt/strmflow
ExecStart=/opt/strmflow/strmflow --listen 0.0.0.0:8686 --data-dir /opt/strmflow/data
Restart=on-failure
RestartSec=5

[Install]
WantedBy=multi-user.target
```

---

## 部署方式二：Docker / Docker Compose 部署（NAS / 飞牛 / 群晖 / Unraid / VPS）

### 1. 使用 `docker-compose.yml` 构建并启动
```bash
docker compose up -d --build
```
`docker-compose.yml` 已默认启用内置健康检查（`strmflow --healthcheck` 探测 `/readyz`）、`stop_grace_period: 30s`（配合应用 25 秒优雅停机排空）以及 `security_opt: [no-new-privileges:true]`；更多环境变量（如 `PUID`/`PGID`、`STRMFLOW_METRICS_*`、`STRMFLOW_ALLOWED_LOCAL_ROOTS`、`STRMFLOW_BLOCK_PRIVATE_OUTBOUND`）与完整说明请参阅 [USAGE.md](USAGE.md)。

### 2. 或直接使用 `docker run`
```bash
docker build -t strmflow:latest .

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
  strmflow:latest
```

启动后浏览器访问 `http://<服务器IP>:8686` 即可进入可视化控制台。

---

## 可观测性端点

- **`GET /healthz`**：存活探针（Liveness），无需鉴权，进程存活即返回 `200 OK`（`{"status":"ok"}`）。
- **`GET /readyz`**：就绪探针（Readiness），无需鉴权；SQLite 健康时返回 `200 OK`（`{"status":"ready"}`），收到停机信号排空期间返回 `503`（`{"status":"draining"}`），数据库异常时返回 `503`（`{"status":"unready"}`）。容器内可直接运行 `strmflow --healthcheck` 探测该端点。
- **`GET /metrics`**：Prometheus 指标端点（`text/plain; version=0.0.4`），默认开启且仅允许回环地址（`127.0.0.1` / `::1`）抓取；可通过 `STRMFLOW_METRICS_ENABLED`、`STRMFLOW_METRICS_LOOPBACK_ONLY`、`STRMFLOW_METRICS_TOKEN` 覆盖配置（未配置专用令牌且已启用面板鉴权时，自动要求 `Authorization: Bearer <auth.api_token>`）。涵盖 HTTP、Google Drive API、同步与工作流执行、活跃任务、SQLite 读写等待与 WAL 体积等指标。

---

## 安全加固特性

- **鉴权与会话保护**：二进制默认仅监听 `127.0.0.1:8686`，且面板鉴权**默认开启**，支持密码登录（HttpOnly 会话 Cookie + 状态变更请求 Same-Origin CSRF 校验 + 登录速率与并发限制）与 `Authorization: Bearer <token>` API 访问；首次初始化未设置 `STRMFLOW_ADMIN_PASSWORD` 时自动生成随机密码并在启动日志中打印一次。
- **敏感凭据脱敏**：配置与工作流读取接口及 HTTP/运行日志均自动脱敏密码、API/Webhook 密钥、OAuth 凭据、代理账密与敏感请求头；表单留空提交时保留已存储密钥。
- **出站 URL 与 SSRF 防护**：默认仅放行 `http`/`https`（代理支持 `socks5`/`socks5h`），拒绝常规 URL 内嵌凭据与云元数据地址（如 `169.254.169.254`、`metadata.google.internal`），并限制重定向最多 5 跳；可通过 `STRMFLOW_BLOCK_PRIVATE_OUTBOUND=true` 开启私网/回环严格拦截，并配合 `STRMFLOW_OUTBOUND_ALLOWLIST` 放行受信任内网主机或 CIDR。
- **本地路径与日志目录隔离**：全局拒绝 `..` 路径穿越与符号链接逃逸，默认拦截受保护系统目录及 `--data-dir`；可通过 `--allowed-local-roots` / `STRMFLOW_ALLOWED_LOCAL_ROOTS` 显式收紧文件管理、同步任务、挂载检测（`sign_file`）与自定义日志目录（默认 `./logs` 始终允许）的可访问范围。

---

## 本地开发与测试

```bash
# 后端测试、静态检查与构建
cargo test --locked
cargo clippy --all-targets --locked
cargo build --locked

# 前端依赖安装、类型检查、Lint、格式化检查与单测
pnpm --dir web install --frozen-lockfile
pnpm --dir web run check      # 依次运行 typecheck / lint / format:check / test
pnpm --dir web run build      # 构建嵌入二进制的前端产物

# 文档与部署一致性检查（与 CI docs-drift 作业一致）
sh scripts/check-docs-drift.sh
```

---

## 参与贡献

欢迎提交 Issue 与 Pull Request！本项目遵循 [Conventional Commits 1.0.0](https://www.conventionalcommits.org/) 提交规范。克隆仓库后，请先启用本地 Git 钩子以在提交时自动校验格式：

```sh
git config core.hooksPath .githooks
```

详细的提交规范、有效/无效示例及分支保护配置说明请参阅 [CONTRIBUTING.md](CONTRIBUTING.md)。
