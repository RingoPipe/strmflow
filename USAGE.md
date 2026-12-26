# StrmFlow 部署与配置使用手册

`StrmFlow` 是一款用于 **Google Drive / OpenList 云盘目录树监控** 与 **STRM / 元数据同步** 的单体工具软件。采用 `Rust + SQLite + Web 管理面板` 编译为独立单文件二进制，无需外部运行时依赖。

> **版本说明**：以 `Cargo.toml` 中的 `version`（当前为 `0.3.3`，与 `web/package.json` 保持同步）作为权威版本号来源；Web 侧边栏版本徽章（`web/src/components/shell/navigation/SidebarHeader.tsx` 中的 `SidebarVersionBadge`）会通过 `GET /api/system/update/status` 动态获取当前运行版本与可用更新状态（请求未就绪时回退显示 `0.3.3`）。

---

## 一、 核心工作机制

1. **网盘底座层（多云源目录树索引 + 增量/拉树调度）**
   - 对纳管的 **Google 团队共享盘（Shared Drive） / 个人盘（`root`）** 建立本地 SQLite 全盘目录树（`gd_nodes`）并记录 `Changes` 增量游标 `StartPageToken`；即使单盘包含数十万至上百万文件，也只需拉取一次目录树基线，后续通过 **Google Push Webhook 实时推送** 或 **定时增量游标轮询** 捕获变更。
   - 同时支持接入 **OpenList** 作为原生云盘源（无需 Google 账号），支持独立配置接口地址、Token/访问密码、根路径、单盘 QPS/抖动限流、分页大小、最大深度与未变更目录剪枝，并直接通过 OpenList API 拉取目录树及下载元数据。
2. **同步任务层（按选定的一个或多个具体子目录生成 STRM）**
   - 扫描是整盘维护的，但 **STRM 输出按具体文件夹映射执行**。
   - 在同步任务的「目录映射」中，可从已扫描的网盘目录树**勾选一个或多个指定子文件夹**（例如只勾选 `/动漫/2025新番`、`/动漫/2026新番`、`/剧场版`，忽略盘内其他杂项文件夹），分别映射到对应的本地 STRM 子目录。
   - **子目录四象限变更判定**：
     - 监控目录外 → 目录外：直接忽略；
     - 监控目录外 → 移入监控子目录：自动展开整个子目录树补建 `.strm` 与元数据；
     - 监控子目录内 → 移出到目录外 / 回收站：自动触发本地 `.strm` 删除与孤儿元数据回收；
     - 监控子目录内改名 / 移动：自动拆解为旧路径清理 + 新路径生成；若同名文件 MD5 或体积变化（洗版升级），自动更新时间戳并触发 Emby 重读流媒体信息。
   - **同目录重名文件保护**：Google Drive 允许同一父目录下存在同名但不同 `File ID` 的文件。当删除其中一个副本时，引擎自动查询本地树是否仍有同名存活节点，若有则保留本地 `.strm` 不误删。

---

## 二、 部署方式

### 方式 1：单文件二进制直接运行（Linux / Windows / macOS）

官方预编译发布归档覆盖 5 个平台：`linux-amd64`、`linux-arm64`、`windows-amd64`、`macos-arm64`、`macos-amd64`（均附带 `SHA256SUMS.txt` 校验文件）：

```bash
# Linux / macOS
chmod +x ./strmflow
./strmflow --listen 0.0.0.0:8686 --data-dir ./data --log-level info

# Windows PowerShell
.\strmflow.exe --listen 0.0.0.0:8686 --data-dir .\data --log-level info
```

命令行参数与环境变量：

| 参数 | 环境变量 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- |
| `--listen` | `STRMFLOW_LISTEN` | `127.0.0.1:8686`（Docker 镜像默认 `0.0.0.0:8686`） | Web 面板、REST API 与 Webhook 监听地址（纯 HTTP） |
| `--data-dir` | `STRMFLOW_DATA_DIR` | `./data` | SQLite 数据库 (`strmflow.db`) 存储目录 |
| `--log-level` | `STRMFLOW_LOG_LEVEL` | *(留空，跟随 SQLite 配置，兜底 `info`)* | 控制台日志级别（支持 `off` / `error` / `warn` / `warning` / `quiet` / `info` / `debug` / `trace` 及模块级 `EnvFilter` 指令，如 `strmflow=debug`、`info,strmflow::engine=debug`）；优先级：`RUST_LOG` > `STRMFLOW_LOG_LEVEL` / `--log-level` > SQLite `LoggingConfig.log_level` > `info` |
| `--log-format` | `STRMFLOW_LOG_FORMAT` | `text` | 控制台日志输出格式（`text` 人类可读 / `json` 结构化 JSON） |
| `--healthcheck` | *(无)* | `false` | 探测本地 `/readyz` 就绪端点，健康退出 `0`，否则退出 `1`（供 Docker `HEALTHCHECK` 使用） |
| `--metrics-enabled` | `STRMFLOW_METRICS_ENABLED` | `true`（未设置时跟随配置） | 是否启用 Prometheus `GET /metrics` 指标采集端点 |
| `--metrics-loopback-only` | `STRMFLOW_METRICS_LOOPBACK_ONLY` | `true`（未设置时跟随配置） | 是否仅允许本机回环地址（`127.0.0.1` / `::1`）抓取 `/metrics` |
| `--metrics-token` | `STRMFLOW_METRICS_TOKEN` | 空（未设置时跟随配置） | `/metrics` 专用 Bearer 鉴权令牌；未设置且面板鉴权开启时，自动回退要求 `auth.api_token` |
| `--allowed-local-roots` | `STRMFLOW_ALLOWED_LOCAL_ROOTS` | *(留空)* | 逗号分隔的本地允许根目录白名单；配置后文件管理、同步任务、挂载检测（`sign_file`）及自定义日志目录（默认 `./logs` 始终允许）仅允许访问白名单内路径，未配置时默认拦截受保护系统目录与 `--data-dir` |
| *(无)* | `STRMFLOW_BLOCK_PRIVATE_OUTBOUND` | `false`（未设置时跟随配置） | 设为 `true` 时严格拦截出站请求访问私网/LAN/Docker/CGNAT/回环地址（优先级高于配置文件 `server.block_private_outbound`） |
| *(无)* | `STRMFLOW_OUTBOUND_ALLOWLIST` | *(留空)* | 逗号或分号分隔的受信任出站主机名、域名后缀或 CIDR 列表（与 `server.outbound_allowlist` 合并生效） |
| *(无)* | `STRMFLOW_ADMIN_PASSWORD` | *(留空，首次启动自动生成随机密码)* | 首次初始化数据库时指定管理员 `admin` 的初始密码；未设置时自动生成高强度随机初始密码并在启动日志中打印一次 |
| *(无)* | `PUID` | `1000`（仅 Docker 容器） | 容器内运行进程的 UID（非负整数）；`Dockerfile` 预建 `/app/data`、`/app/logs` 与 `/Media` 并归属 `1000:1000`。降权时会保留容器通过 `group_add` 注入的非零附加组，若挂载的 Docker Socket 为非零 GID 的组可写套接字也会自动加入该 GID（绝不自动加入 GID `0`）。显式设置时入口脚本会递归对齐数据目录与 `/app/logs` 属主；若受限挂载（如 NAS、NFS `root_squash`、SMB 或 rootless 卷）导致 `chown` 失败，只要数据目录及现有 SQLite 文件对目标 `PUID:PGID` 可写仍会告警并继续启动，缺少写权限则报权限错误并中止启动；若已挂载的 Docker Socket 对目标 `PUID:PGID` 与附加组不可读写，启动时会输出告警日志。与 `PGID` 均未设置时，数据目录、`/app/logs`、`/Media` 及已挂载 Docker Socket 均可访问则自动降权为 `1000:1000`，否则保持 `root` 并打印说明以兼容现有权限挂载 |
| *(无)* | `PGID` | `1000`（仅 Docker 容器，若仅设 `PUID` 则跟随 `PUID`） | 容器内运行进程的 GID（非负整数）；与 `PUID` 及容器非零 `group_add` 附加组配合控制容器内文件、Docker Socket 读写权限及启动前的数据目录写权限校验（受限挂载 `chown` 失败时：可写则告警后继续，不可写则报错退出） |
| *(无)* | `UMASK` | *(留空，跟随容器默认 `022`)* | 可选 3～4 位八进制进程权限掩码（如 `002` 或 `000`）；未设置时保持默认 `022` 以保护 `/app/data` SQLite 数据库，同时媒体输出目录与 `.strm`/元数据文件会自动继承最近已有祖先目录的权限位与非 root 属主（兼容 Emby/Jellyfin 刮削写入） |
| *(无)* | `STRMFLOW_DOCKER_SOCKET` | `/var/run/docker.sock` | 面板内 Docker 热自更新连接的 Docker Engine Unix Socket 路径（挂载后自动启用面板一键更新与空闲自动更新，失败自动回滚；非 root 运行且配合 `no-new-privileges:true` 时，入口脚本会自动加入该套接字的非零组可写 GID 并保留 `group_add` 附加组，若因权限不足导致 `/_ping` 失败会在启动和探测日志中输出告警） |
| *(无)* | `STRMFLOW_UPDATE_REPO` | `RingoPipe/strmflow` | 检测更新时查询的 GitHub 仓库（`owner/repo`） |
| *(构建期)* | `STRMFLOW_BUILD_COMMIT` | `unknown` | 编译期注入的 Git 提交短哈希，用于 `:dev` 测试通道比对远端更新 |
| *(构建期)* | `STRMFLOW_BUILD_CHANNEL` | `stable` | 编译期注入的发布通道标识（`stable` 或 `dev`），用于无容器标签时的默认通道回退 |

> **首次启动管理员密码**：首次初始化数据库时，可通过环境变量 `STRMFLOW_ADMIN_PASSWORD` 指定管理员 `admin` 的初始密码；若未设置，程序会自动生成高强度随机初始密码并在首次启动日志中输出一次。

### 方式 2：Docker Compose 部署

> 官方镜像提供 `:latest`、`:0.3.3`、`:0.3`（稳定版）与 `:dev`（测试预览版）标签；镜像构建阶段（`Dockerfile`）使用 `corepack enable` + `pnpm install --frozen-lockfile` 与 `web/pnpm-lock.yaml` 构建前端静态资源，与本地 `build.sh` / `build.ps1` 保持一致。

```yaml
services:
  strmflow:
    # 默认从当前目录源码构建；若直接使用官方预构建镜像，可注释 `build: .` 并改用 ghcr.io/ringopipe/strmflow:latest
    build: .
    image: strmflow:latest
    container_name: strmflow
    restart: unless-stopped
    # 配合应用 25s 优雅停机排空窗口，预留 5s 缓冲
    stop_grace_period: 30s
    security_opt:
      - no-new-privileges:true
    logging:
      driver: json-file
      options:
        max-size: "10m"
        max-file: "3"
    # 使用内置 --healthcheck 探针检测 /readyz 就绪端点（无需额外安装 curl）
    healthcheck:
      test: ["CMD", "/usr/local/bin/strmflow", "--healthcheck"]
      interval: 30s
      timeout: 5s
      retries: 3
      start_period: 10s
    ports:
      # 若前置 Nginx / Caddy / Traefik 反代，建议改为 "127.0.0.1:8686:8686" 避免公网直接暴露纯 HTTP 端口
      - "8686:8686"
    environment:
      - TZ=Asia/Shanghai
      - STRMFLOW_LISTEN=0.0.0.0:8686
      - STRMFLOW_DATA_DIR=/app/data
      - STRMFLOW_LOG_FORMAT=text
      # （可选）首次初始化数据库时指定管理员 admin 初始密码；留空则自动生成随机密码并打印一次（初始化完成后建议移除或轮换）
      # - STRMFLOW_ADMIN_PASSWORD=change-me
      # （可选）启动日志级别覆盖（未设置时跟随 SQLite 日志配置，兜底 info）
      # - STRMFLOW_LOG_LEVEL=info
      # （可选）Prometheus /metrics 端点运行时覆盖配置
      # - STRMFLOW_METRICS_ENABLED=true
      # - STRMFLOW_METRICS_LOOPBACK_ONLY=true
      # - STRMFLOW_METRICS_TOKEN=
      # （可选）严格阻止出站请求访问私网/LAN/回环地址，并配合白名单放行受信任内网主机或 CIDR
      # - STRMFLOW_BLOCK_PRIVATE_OUTBOUND=false
      # - STRMFLOW_OUTBOUND_ALLOWLIST=192.168.1.0/24,emby.local
      # （可选）显式限制文件管理、同步任务、挂载检测及自定义日志目录可访问的本地根目录白名单（逗号分隔）
      # - STRMFLOW_ALLOWED_LOCAL_ROOTS=/Media,/mnt/rclone
      # （可选）指定运行进程的 UID/GID/UMASK（未设置时：挂载目录可写则自动降权为 1000:1000，否则保持 root 以兼容现有 root 权限挂载）
      # - PUID=1000
      # - PGID=1000
      # - UMASK=002
      # （可选）面板检测更新与容器热自更新运行时覆盖配置
      # - STRMFLOW_DOCKER_SOCKET=/var/run/docker.sock
      # - STRMFLOW_UPDATE_REPO=RingoPipe/strmflow
    # （可选）为非 root 容器显式附加宿主机组（如宿主机 docker 组 GID）；与 no-new-privileges:true 兼容
    # group_add:
    #   - "999"
    volumes:
      # SQLite 目录树与配置文件持久化目录
      - ./data:/app/data
      # （可选）持久化按天落盘的应用运行日志
      # - ./logs:/app/logs
      # 本地生成的 STRM 与元数据媒体库目录
      - /path/to/local/Media:/Media
      # （可选）挂载 Docker Socket 以开启面板一键更新与空闲自动更新（含失败自动回滚；授予宿主机容器管理高权限，按需启用）
      # - /var/run/docker.sock:/var/run/docker.sock
      # （可选）仅在使用本地挂载路径模式或常规本地目录扫描时挂载
      # - /mnt/rclone:/mnt/rclone:rslave
```

> **路径与日志目录说明**：若希望免配 Emby 路径映射，建议让 `StrmFlow` 容器与 `Emby` 容器挂载相同的容器内目标路径（例如均挂载为 `/Media`，并在其下按任务输出到 `/Media/strm/...`）；若路径不同，可在「服务联动 > 媒体服务器 > 编辑服务器 > 路径映射」中添加前缀替换规则。容器标准输出默认通过 `logging` 配置 `json-file` 日志轮转（`max-size: "10m"`、`max-file: "3"`）避免占满磁盘；应用落盘日志目录 `/app/logs` 在镜像构建时预建并归属 `1000:1000`，启动时由 `docker-entrypoint.sh` 校验可写性并在配置 `PUID`/`PGID` 时自动对齐属主。

### 可观测性与运维端点

- **存活探针 `GET /healthz`**：无需鉴权，进程存活即返回 `200 OK`（`{"status":"ok"}`）。
- **就绪探针 `GET /readyz`**：无需鉴权，执行非阻塞 SQLite 健康检查；正常返回 `200 OK`（`{"status":"ready"}`），收到 `SIGTERM`/`SIGINT` 进入优雅停机排空期返回 `503`（`{"status":"draining"}`），数据库异常返回 `503`（`{"status":"unready"}`）。Docker 容器使用内置 `strmflow --healthcheck` 自动探测 `/readyz`。
- **请求链路追踪（`X-Request-Id`）**：所有 HTTP 请求（含 `/healthz`、`/readyz` 与 `/metrics`）均由追踪中间件校验入站 `X-Request-Id`（允许最长 128 字符的 ASCII 字母、数字及 `-` `_` `.` `:`；缺失或非法时自动生成 UUID v4），将其绑定到日志 Span 且不记录原始查询参数，并在响应头中原样回传 `X-Request-Id`。
- **系统状态与日志健康（`GET /api/system/status`）**：除运行状态 `status`、`db_ok`、`uptime_seconds` 与内存缓冲日志数 `buffered_logs` 外，还暴露异步磁盘日志健康计数 `dropped_log_events`（通道满丢弃事件数）与 `disk_log_write_errors`（落盘 I/O 错误数）。
- **Prometheus 指标 `GET /metrics`**：输出标准 Prometheus 文本格式（`text/plain; version=0.0.4; charset=utf-8`），默认开启且仅允许回环地址抓取。鉴权优先级为：
  1. 若已配置 `metrics_token`（或 `STRMFLOW_METRICS_TOKEN`），所有抓取请求均须携带 `Authorization: Bearer <metrics_token>`；
  2. 未配置专用令牌但面板鉴权开启时，所有接口（含回环地址）均须携带 `Authorization: Bearer <auth.api_token>`；
  3. 暴露指标涵盖 HTTP 请求量与耗时（`strmflow_http_*`）、Google Drive API 调用/限流等待/重试/号池错误与内存下载体积超限拒绝（`strmflow_gdrive_*`、`strmflow_gdrive_download_size_limit_rejections_total`）、同步与工作流执行（`strmflow_sync_*`、`strmflow_workflow_*`）、后台任务异常与 Push 通道续期（`strmflow_background_*`、`strmflow_watch_renewals_total`）、活跃任务、删除熔断与超大元数据护栏（`strmflow_active_jobs`、`strmflow_pending_approval_batches`、`strmflow_pending_oversized_meta_batches`、`strmflow_circuit_breaker_triggers_total`、`strmflow_oversized_meta_skipped_total`、`strmflow_oversized_meta_actions_total`）、SQLite 读写等待/WAL 体积与反序列化错误（`strmflow_sqlite_*`、`strmflow_db_json_deserialize_errors_total`）、异步磁盘日志健康（`strmflow_log_*`：`strmflow_log_dropped_events_total`、`strmflow_log_write_errors_total`）、下游集成请求（`strmflow_integration_*`）、SSE 实时日志流（`strmflow_sse_*`）、异步通知队列（`strmflow_notify_*`）、应用内自更新（`strmflow_updater_*`）、文件归档流式下载（`strmflow_archive_*`）以及进程运行时长（`strmflow_process_uptime_seconds`）。
- **优雅停机**：进程收到 `SIGTERM` / `SIGINT` 后会立即切换 `/readyz` 为 `draining`、向活跃同步/工作流任务发送协作取消信号，并等待最多 25 秒完成任务与后台调度排空；容器入口脚本（`docker-entrypoint.sh`）全程通过 `exec` / `exec setpriv` 以 PID 1 启动主进程，确保信号直达。

---

## 三、 模块配置指南

### 1. 网盘管理 > 账号授权
点击右上角 **「添加账号」**，支持三种方式：
1. **Google OAuth 在线授权**：
   - 在 Google Cloud Console 启用 `Google Drive API`，创建 **Web 应用** 类型的 OAuth 客户端，将面板显示的 `Redirect URI`（如 `http://127.0.0.1:8686/api/oauth/callback`）加入「已获授权的重定向 URI」。
   - 选择授权范围：日常监控与下载元数据选 **`drive.readonly`（只读安全锁）** 即可；仅在需要将本地刮削元数据反向上传回网盘时选择 `drive`。
   - **全局默认回调地址（`server.oauth_redirect_uri`）**：可在「系统 > 系统设置 > Google Push 监听」中配置全局默认 `server.oauth_redirect_uri`；新建 OAuth 账号或对已有账号原位重新授权时会自动继承该地址，也支持单次覆盖，同时后端会动态接管已配置的同域名回调路径完成自动回跳。
   - **远程 NAS 换取技巧**：若服务部署在无浏览器的远程 Linux 服务器，点击「打开 Google 授权页」同意授权后，浏览器跳转到 `127.0.0.1` 提示无法访问属正常现象，直接复制浏览器地址栏完整 URL（含 `?code=...`）粘贴到「步骤 2」点击「换取 Token」即可完成绑定。
2. **导入 `rclone.conf`**：粘贴已有 Rclone 配置文件内容，自动批量提取账号凭证与 `team_drive` 共享盘。
3. **手动录入 Token**：直接填入已有的 `Client ID`、`Client Secret` 与 `Refresh Token`。

绑定账号后，在账号行点击 **「扫描共享盘」** 即可将名下团队盘加入监控底座。

在 **「网盘管理 > 账号授权」** 顶部标签页中，除「账号列表」外，还提供以下多账号与服务账号（SA）能力：

- **号池与调度**（多账号并发调度）：
  1. 点击新建/编辑号池，勾选多个 OAuth 或 SA 账号组成并发号池，并在网盘配置中将目标共享盘绑定至该号池。
  2. 选择 **API 调度策略**：支持 **最小并发 + 健康度优先（推荐）**、**轮询分发（Round-Robin）** 与 **主备故障转移**，自动避开限流或慢响应账号。
  3. 运维与健康管理：支持 **测试号池账号**、**重置号池/单账号健康状态**、**失效账号体检与清理**，以及 **共享盘角色探测**（自动识别 `管理员` / `内容管理员` / `贡献者` / `查看者` / `无权限` 等角色）；结合 **本地只读保护锁** 可防止只读任务误触发云端写删。
- **批量导入 SA**（Service Account JSON 导入）：
  - 支持直接上传或粘贴多个 Google Service Account JSON 凭证文件，自动解析 `client_email` 与私钥并批量导入，可直接归入指定号池。
- **全自动 SA 向导**（GCP 自动签发与权限管理）：
  - 使用已授予 GCP 权限的 OAuth 账号，通过官方 REST API（`Cloud Resource Manager` / `IAM` / `Service Usage` / `Google Drive` / `Cloud Identity`）列出或选用 GCP 项目，批量签发 SA 并自动归入号池。
  - 支持四种共享盘授权模式：**域名组织群组**、**免费 Google 群组**、**管理员直加共享盘** 与 **仅建号不授权**，可按需授予 `查看者 (Viewer)`、`内容管理员 (Content Manager)` 或 `贡献者 (Contributor)` 角色。
  - 内置权限回收与 **Dry-Run 预览清理**，可在正式撤销群组/权限前核对所有待清理项。

---

### 2. 网盘管理 > 网盘与目录树
- **多云源接入（Google Drive / OpenList）**：
  - **Google Drive**：首次添加网盘后，点击 **「全量拉取」** 建立本地 SQLite 目录树基线并初始化 `StartPageToken`（可在「系统 > 运行日志」查看实时拉取页数进度）。若已配置公网 HTTPS 反代域名，可点击 **「注册 Push」** 开启 Google 官方实时推送（系统后台会在 7 天到期前 24 小时自动续期）；若在内网无公网域名，无需注册 Push，直接在同步任务中开启「增量轮询」即可。
  - **OpenList 云源**：在添加/编辑网盘时将云源类型切换为 `OpenList`（无需绑定 Google 账号），填写 OpenList 服务地址（`host`）、认证令牌（`token`）、挂载根路径（`root_path`，默认 `/`）、可选目录密码（`password`），以及限流与遍历参数（`qps_limit`、`jitter_min_ms`/`jitter_max_ms`、`per_page`、`max_depth`、`force_refresh`、`prune_unchanged_dirs`）。保存前可点击测试连接（`POST /api/drives/test-source`）验证连通性与样本条目；支持全量拉树、STRM 同步与元数据直连下载（Push 实时监听、增量游标轮询与云端重名整合仅适用于 Google Drive）。
- **目录树浏览与选目录**：
  - 直接浏览本地 SQLite 目录树（本地快速查询，不消耗 Google API 配额）。
  - **多目录勾选**：勾选需要生成 STRM 的多个具体文件夹，点击右上角 **「以勾选的 N 个文件夹新建同步任务」** 即可直达任务配置。
- **重名检测与整合**（Drive Dedupe）：
  - 在「重名检测与整合」标签页查看当前网盘中同目录下的重名文件、重名文件夹及 `0B` 空文件统计，并按类型筛选检查。
  - 点击 **「一键整合（合并与去重）」** 配置清理选项：合并同名目录、大小与 MD5 一致文件去重（保留最新一份）、不同体积重名文件的保留策略，以及 **清理空文件夹**（移入回收站前会二次校验云端目录为空）。
  - **安全执行流程**：需先点击 **「生成预览 (Dry-Run)」** 核对拟操作清单，确认无误后再执行正式整合；所有被移除项均移入 Google Drive 回收站（30 天可恢复）。注意：正式执行需至少一个云端角色为「内容管理员/管理员」且关闭了本地只读锁的账号。

---

### 3. 网盘管理 > 文件管理
统一管理多种存储介质（本地媒体根目录、挂载目录与已接入的 Google Drive），支持双栏/多选、右键菜单与快捷键操作：
- **存储介质与本地根目录**：在左侧介质栏查看已接入网盘，并可按需新增或移除本地目录根路径（如 `/Media`），用于直接管理本地 STRM 与媒体资产。
- **浏览、搜索与预览编辑**：支持目录浏览、关键词搜索、新建文件夹、复制、移动、删除（Google Drive 为移入回收站），以及在线预览与编辑 `.strm`、`.nfo`、字幕等文本文件。
- **积木模板批量重命名**：选中多个文件/目录后，在右键菜单选择 **「批量重命名...」**，既可配置替换/正则/编号规则，也可使用可视化 **「积木模板」** 编辑器（内置 4 套快捷预设、必填实线块、空值自动省略连接符的虚线可选块、拖拽/按钮调序及自动提取字段手动覆盖），并通过全宽双行字符级差异预览与「仅看变更」过滤核对无误后再批量执行。
- **流式下载与多格式打包（含 `Range 206` 断点续传）**：支持单文件直下（`GET /api/fm/download`）以及多选/目录流式打包下载（`POST /api/fm/download-archive/prepare` + `GET /api/fm/download-archive/:token`），提供 4 种归档格式：`ZIP 无压缩归档`（自动启用 ZIP64 突破 4 GiB 限制并输出精确大小）、`TAR 原始归档`（支持 HTTP `Range 206` 多线程分片与断点续传）、`ZIP 标准压缩` 与 `TAR.GZ`。
- **网盘 ↔ 本地 STRM 对照**：在工具栏点击 **「对照 STRM」** 或右键选择 **「对照本地 STRM」**，指定对应的本地 STRM 目录，自动比对并列出 **缺失 STRM** 与 **本地多余孤儿 STRM**，支持直接 **补生成缺失 STRM** 或 **清理孤儿 STRM**。
- **本地目录整理**：在本地目录中点击 **「目录整理」**（或右键 **「本地目录整理」**），采用「先预演 · 再清理」模式扫描并清理本地孤儿文件与空目录。
- **快捷同步与刷新**：可直接对选定云端目录发起快速 STRM/元数据同步（支持预演），并直接触发下游 Rclone/Emby 刷新。

---

### 4. STRM 同步 > 同步任务（核心）
新建或编辑任务包含 6 个配置分栏：

#### (1) 目录映射
- **目标网盘**：选择已建立目录树的网盘；若留空则作为纯本地挂载盘扫描任务。
- **STRM 输出根目录**：例如 `/Media/strm/Anime`。
- **监控目录列表**：点击 **「从网盘目录树勾选文件夹」** 可一次勾选多个云端文件夹：
  - 示例：勾选 `/my-drive/2025新番`（输出子目录 `2025新番`）与 `/my-drive/2026新番`（输出子目录 `2026新番`）。
  - 全量对账清理孤儿 `.strm` 时，**仅扫描当前任务映射的目标子目录**，绝不误删输出根目录下属于其他网盘或其他任务的文件夹。

#### (2) 调度触发
- **实时 Webhook 触发**：响应 Google Push 实时变更通知。
- **增量轮询间隔 (秒)**：定时调用 `Changes.List` 拉取游标增量（无公网域名用户的准实时方案，仅消耗 1 次轻量 API 请求）。
- **定期全量对账 (小时)**：按周期执行全量树比对兜底。

#### (3) STRM 规则
- **本地挂载路径模式**：`.strm` 内写入本地挂载盘绝对路径（如 `/mnt/rclone/my-drive/2026新番/Show/S01E01.mkv`）。
- **远程直链 URL 模式**：内置 `CloudDrive2`、`Alist / OpenList (/d/...)`、`FastEmby / Redia` 与自定义前缀拼接，自动处理中文及特殊字符（`#`、`?`、`%`、空格、方括号）的百分号编码。

#### (4) 过滤条件
- 配置视频后缀白名单、最小视频体积门槛（过滤小于指定 MB 的 sample 预告片）、排除关键词，并默认开启 **跳过 `BDMV/STREAM` 与 `VIDEO_TS` 原盘碎片**。

#### (5) 元数据同步（视频存活期）
提供四组快速预设及三个正交控制项：
- **缺失补齐方式**：网盘有 `.nfo`/海报/字幕而本地缺失时，通过 `Google Drive API 直连下载`、`从本地挂载目录复制` 或 `关闭`。
- **差异冲突处理**：本地与网盘均存在同名元数据但内容不同时，可选 `保留本地文件`（保护本地 Emby/TMM 刮削成果）、`以网盘覆盖本地`、`保留修改时间较新者`、`保留本地并上传覆盖网盘`。
- **本地独有元数据**：当服务端直接在本地 STRM 目录生成了网盘没有的 `.nfo`/海报时，可选 `保留本地`、`仅网盘显式删除时跟随清理`、`删除本地`、`上传至网盘`（上传自带 `self_uploads` MD5 指纹防回环机制）。

#### (6) 清理与保护（视频消亡期）
- **关联元数据回收**：删除某个 `.strm` 时，按严格文件名前缀边界（防 `E01` 误伤 `E010`）精准清理配对的 `.nfo`、`-thumb.jpg`、字幕等；若同目录仍存在其他分辨率版本（如删了 `1080p` 但 `2160p` 仍在），自动保留共享的 `poster.jpg` / `fanart.jpg` / `tvshow.nfo`；当季目录或剧集目录所有视频全部清空时，自动级联回收目录级公共海报。
- **整目录合并删除**：当网盘直接删除整个剧集文件夹时，若本地目录内不含受保护的手调字幕或未知独占资产，直接合并为一次目录级移除并仅向下游发送 1 次目录刷新事件。
- **删除阈值拦截**：单次拟删除 `.strm` 数量超过 `单次删除数量上限`（默认 `200`）或占总库比例超过 `单次删除比例上限`（默认 `0.15` 即 `15%`）时，自动挂起删除队列并在「概览 / 执行记录」等待人工确认，防止网盘误移目录导致 Emby 媒体库被清空重新刮削。

> **建议流程**：新任务保存后，先在列表点击 **「演练」**（Dry-Run 零落盘模拟），核对新建与删除数量符合预期后，再点击 **「全量」** 正式生成。

---

### 5. STRM 同步 > 工作流编排
在 **「STRM 同步 > 工作流编排」** 中通过可视化 DAG 画布拖拽节点与连线，将定时任务、外部 Webhook、内部事件与同步/去重/刷新/通知动作自由组合：
- **新建与内置模板**：支持点击 **「新建空白工作流」** 从零搭建，或直接套用内置模板（如「每晚 03:00 全量拉树 + 同步 + 条件判断通知」「Webhook 触发重名体检与通知」「Push 变更后延时刷新 Rclone 与通知」）。
- **触发方式**：
  1. **手动触发**：在控制台随时点击立即运行。
  2. **Cron 定时触发**：在定时触发节点配置 5 段 Cron 表达式（`分 时 日 月 周`，按容器/宿主机本地时区执行，如 `0 3 * * *`）。
  3. **外部 Webhook 触发**：通过 `POST /api/workflows/<工作流ID>/trigger` 触发执行，支持查询参数 `?token=<密钥>` 或请求头 `X-Workflow-Token: <密钥>` 鉴权，并支持附加 `?async=true` 立即返回并转入后台异步执行；创建工作流或点击 **「重置 Webhook 密钥」** 时密钥仅展示一次，请及时复制保存（重置后旧地址立即失效）。
  4. **内部事件触发**：监听系统内部事件（如 `drive_push_completed`）自动串联后续联动作业。
- **动作、条件与执行历史**：画布支持全量拉树（`drive_pull_tree`）、增量拉取变更（`drive_incremental`）、按目录树同步（`task_sync`）、媒体迁移（`media_migrate`）、重名与空项预览/整合（`drive_dedupe`）、延时等待（`delay`）、条件分支（`condition`，如判断是否存在变更、是否发现重名、Webhook 入参包含关键词）、分支汇合（`merge`）、刷新 Rclone 缓存（`rclone_refresh`）、Emby 刷新（`emby_refresh`）、消息通知（`notify_message`）与自定义 HTTP 请求（`http_request`）节点；每次运行结果与摘要均可在工作流执行记录中回溯。

---

### 6. 服务联动
- **挂载与缓存**：
  - **Rclone 实例 & 全局正则映射**：网盘变更后先调用 Rclone RC (`/vfs/refresh`) 刷新对应父目录缓存，支持全局共享正则与实例专属正则转换路径；开启 `阻塞等待完成` 可确保缓存生效后再执行后续动作。
  - **Alist 实例**：变更后自动刷新 Alist 目录缓存。
  - **掉盘检测**：配置本地挂载标志文件 (`sign_file`) 或远程 URL；绑定到同步任务后，每次运行前先探活，掉盘时立即熔断中止同步。
- **媒体服务器 (Emby / Jellyfin)**：
  - **服务器列表**：支持多台 Emby 与 Jellyfin 实例（Jellyfin 自动使用无 `/emby` 前缀的标准路由与 `X-Emby-Token` 鉴权，并保留反向代理子路径如 `/jellyfin`），可独立开启 `STRM 增删`、`元数据变更`、`同名洗版` 局部扫库触发，内置「按任务生成路径映射」、「测试连接获取媒体库」与 **媒体库 STRM 巡检工作台**。注：神医助手（StrmAssistant）外挂字幕单集同步仅适用于 Emby，Jellyfin 节点会自动跳过该接口。
  - **手动指定路径刷新**：无需发生网盘变更，随时输入或点选任意目录/单文件强制通知 Emby / Jellyfin 刷新元数据与图片。
  - **Webhook 回调与同步删除**：将回调 URL 配置到 Emby Webhooks 中，可实现新媒体入库消息转发，以及在 Emby 客户端删除影片时反向清理本地对应的 `.strm`。
- **消息与 Webhook**：
  - **Telegram / 企业微信 / 自定义推送**：推送增量目录树汇总、全量任务统计、异常告警与 Emby 入库消息。
    - **Telegram Rich Message 工作台与 16:9 封面管线**：支持 Bot API 10.1+ Rich HTML 富卡片（双列紧凑表、折叠 `<details>`、`language-diff` 变更块、`tg-time` 与内联封面图）、自定义模板库（新建/保存/复制/删除/切换）、全事件底部按钮可视化编辑器（含 Bot API 9.4 按钮配色与变量插值）、桌面与手机 360px 双端实时预览以及标准 HTML 一键转译 Rich HTML；Emby 封面支持在「横版背景图 (16:9)」与「竖版海报 (2:3)」间切换，按「本地 STRM 根目录邻近图 → 可选 TMDB API → Emby `Backdrop/Thumb/Primary` → Webhook 附件」四级降级获取。
  - **下游业务 Webhook**：面向外部自动化工具分发标准化事件，支持：
    1. `native_json`：标准化 JSON 对象（含 `event`、`timestamp`、`task_name`、`drive_id` 与 `changes` 变更数组），配置密钥时附带 `X-StrmFlow-Signature: sha256=...` HMAC 签名；
    2. `clouddrive2_compat`：兼容 CloudDrive2 0.9.8 `file_notify` 报文结构；
    3. `custom_template`：自定义 JSON 模板，按单条变更渲染，支持 `{{ACTION}}`（别名 `{{action}}`）、`{{FILE_PATH}}`（别名 `{{path}}`）、`{{LOCAL_PATH}}`、`{{IS_DIR}}`、`{{FILE_SIZE}}`、`{{TASK_NAME}}` 变量替换（字符串变量自动 JSON 转义）。

---

### 7. 系统 > 系统设置
通过左侧七大子项分别管理：
- **常规与访问鉴权**：开启面板登录密码保护、修改管理员密码与重置外部调用 `API Bearer Token`。
  - **安全加固与 HTTPS 运维说明**：
    - **鉴权与会话**：受保护 API 由 `auth_guard_middleware` 保护，支持 `Authorization: Bearer <token>` 请求头或登录后签发的 `HttpOnly` 会话 Cookie（Cookie 鉴权下的状态变更请求强制执行 Same-Origin CSRF 校验，登录接口内置速率限制与并发控制）；外部触发工作流 Webhook 单独通过 `/api/workflows/:id/trigger` 的 `?token=<密钥>` 或 `X-Workflow-Token` 请求头校验。
    - **敏感凭据脱敏**：配置查询（`GET /api/config`）、工作流查询及 HTTP/运行日志均自动脱敏密码、API/Webhook 密钥、OAuth 凭据、代理账密与敏感自定义请求头；更新配置时留空对应字段将保留已存密钥。
    - **出站 URL 与 SSRF 防护**：所有出站请求默认仅允许 `http`/`https`（代理支持 `socks5`/`socks5h`），拒绝常规 URL 内嵌凭据及云元数据地址（如 `169.254.169.254`、`metadata.google.internal`），并限制最多跟随 5 次重定向；开启 `block_private_outbound`（或 `STRMFLOW_BLOCK_PRIVATE_OUTBOUND=true`）后将进一步阻止私网/回环目标，可通过 `outbound_allowlist` / `STRMFLOW_OUTBOUND_ALLOWLIST` 放行受信任内网主机或 CIDR。
    - **本地路径边界隔离**：文件管理、同步任务、挂载检测（`sign_file`）及日志目录（`logging.log_dir`）均拒绝 `..` 路径穿越与符号链接逃逸，默认拦截受保护系统目录与 `--data-dir`；配置 `--allowed-local-roots` / `STRMFLOW_ALLOWED_LOCAL_ROOTS` 后仅允许访问白名单内路径（默认日志目录 `./logs` 始终允许）。
    - **HTTPS 与 Host 限制**：开启 **「限制域名访问」**（`server.restrict_to_domain`）前须先配置有效的 `server.public_url`；启用后服务端中间件会将请求头 `X-Forwarded-Host` / `Host` 与 `server.public_url` 主机名比对，不匹配返回 `HTTP 403`（配置读取异常时 fail-closed 返回 `HTTP 503`），同时放行 `/healthz`、`/readyz` 与 `/metrics` 容器探针端点。StrmFlow 运行时仅绑定纯 HTTP `TcpListener` 且不提供内置 TLS 终结；如需 HTTPS 加密访问，请在 StrmFlow 前置 **Nginx / Caddy / Traefik** 反向代理完成 TLS 终结并透传 `X-Forwarded-Host` 与 `X-Forwarded-Proto`。
- **网络代理与限流**：配置 HTTP/SOCKS5 代理、Google API QPS 令牌桶速率（推荐 `4.0` QPS）与分页延迟。
- **Google Push 监听**：配置公网回调域名、防抖聚批窗口秒数与兜底轮询周期。
- **默认同步规则**：配置新建同步任务默认继承的输出根目录、直链地址、视频/元数据后缀与过滤规则。
- **日志文件策略与运行期热调级**：设置日志级别、按天落盘目录与单文件上限，并支持后台定时过期日志清理与点击 **「立即清理日志文件」** 手动删除历史日志。
  - **运行期日志级别控制**：通过 `GET /api/logs/level` 与 `PUT /api/logs/level`（或在「系统 > 运行日志」工具栏点击一键 Debug 开关）可在不重启进程的情况下动态切换全局级别（`off` / `error` / `warn` / `quiet` / `info` / `debug` / `trace`）或模块级 `EnvFilter` 指令（如 `info,strmflow::engine=debug`）。
  - **定时日志清理说明**：后台定时日志清理调度器默认启用，默认配置为 `cleanup_enabled: true`、`retention_days: 7`、`cleanup_cron: "0 3 * * *"`（按本地时区依据 5 段 Cron 表达式每日凌晨 03:00 自动清理超过保留天数的历史日志文件）；也可随时使用面板中的 **「立即清理日志文件」** 按钮手动清理。
- **版本检测与应用内自更新**：在「系统 > 系统设置 > 版本与系统更新」中通过 `GET /api/system/update/status`、`POST /api/system/update/check` 与 `POST /api/system/update/apply` 检测并执行升级，支持 `auto` / `stable` / `dev` 通道切换及跨通道防 Compose 漂移确认；Docker 环境挂载 `/var/run/docker.sock` 可经由临时自清理助手容器热切换镜像（保留网络与卷配置，启动失败自动回滚），原生二进制支持校验 `SHA256SUMS.txt` 后原子替换，同时兼容 Watchtower HTTP API。
- **配置备份与恢复**：导出或恢复全量 JSON 配置文件。

---

## 四、 本地开发、测试与贡献

```bash
# 后端格式、静态检查与测试
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked

# 前端安装、质量门禁（typecheck / lint / format:check / test）、覆盖率与 E2E 测试、构建
pnpm --dir web install --frozen-lockfile
pnpm --dir web run check
pnpm --dir web run typecheck:e2e
pnpm --dir web run test:coverage
pnpm --dir web run build
pnpm --dir web run test:e2e
pnpm --dir web run test:e2e:fullstack

# 仓库一致性、规范与测试卫生检查脚本（均含自测）
sh scripts/check-docs-drift.sh --self-test
sh scripts/check-docs-drift.sh
docker compose -f docker-compose.yml config -q
sh scripts/check-conventional-commit.sh --self-test
sh scripts/check-comment-style.sh --self-test
sh scripts/check-comment-style.sh --prod
sh scripts/check-comment-style.sh --all --max-violations 686
sh scripts/check-test-timing-hygiene.sh --self-test
sh scripts/check-test-timing-hygiene.sh
```

提交代码前请启用本地 Conventional Commits 校验钩子，详见 [CONTRIBUTING.md](CONTRIBUTING.md)：

```sh
git config core.hooksPath .githooks
```
