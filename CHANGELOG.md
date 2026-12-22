# Changelog

All notable changes to StrmFlow are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### 修复
- 为应用内更新管理器（`UpdateManager`）补充 RAII 运行态守卫与重启租约，避免并发更新或异常退出时状态残留。
- 修正增量同步熔断阈值计算逻辑并加固本地挂载点探测，降低异常场景下的误熔断与漏检风险。
- 统一云盘直链 URL 编解码实现并引入路径段安全前缀映射，修复同步与下游集成中的编码与路径边界不一致问题。

## [v0.3.3] - 2026-12-15

### 新增
- 升级 Telegram Rich Message 模板工作台，支持 Bot API 10.1+ 富卡片（双列紧凑表、折叠 `<details>`、`language-diff` 变更块、`tg-time` 与内联封面图）、自定义模板库（新建/保存/复制/删除/切换）、全事件底部按钮可视化编辑器（含 Bot API 9.4 按钮配色与变量插值）、桌面与手机 360px 双端实时预览以及标准 HTML 一键转译 Rich HTML。
- 新增 Emby 16:9 横版背景图与 2:3 竖版海报切换能力，并实现本地 STRM 根目录邻近图 → 可选 TMDB API（v3 Key / v4 Token）→ Emby `Backdrop/Thumb/Primary` → Webhook 附件四级封面降级管线，同时修复工作台实时测试无封面的问题。
- 新增媒体规格与制作组自动解析，从文件名与剧集目录提取画质、来源、视频编码、HDR/DoVi、音频（含 `TrueHD 7.1 Atmos`）、制作组（含 `@` 联合制作组与 `&` 字幕组）及中文字幕语言标签。
- 新增文件管理流式下载与多格式打包，支持单文件与多选直接下载，以及 `ZIP 无压缩归档`（自动启用 ZIP64 突破 4 GiB 限制并输出精确大小）、`TAR 原始归档`（支持 HTTP `Range 206` 多线程分片与断点续传）、`ZIP 标准压缩` 与 `TAR.GZ` 四种打包格式。
- 重构企业微信自建应用与群机器人通知推送，支持自动选择图文卡片、彩色 Markdown 或纯文本模式、UTF-8 字节安全分段截断与实时预览。
- 更新品牌图标与浏览器 Favicon；后端 `emit_log` 支持按 `off / error / warn / quiet / info / debug / trace` 与模块级 `EnvFilter` 精确过滤，新增 `GET/PUT /api/logs/level` 接口与「运行日志」一键 Debug 开关，并补齐全部 14 种同步触发模式的徽章与批次筛选。

### 修复
- 修复文件下载与 `Range 206` 响应被全局 HTTP gzip 中间件二次压缩导致客户端大小未知或续传失败的问题，并放宽文件管理操作列宽度与右键菜单防重入。
- 修复仪表盘「媒体库海报墙」出现重复入库卡片的问题（按服/库/片名/类型/年份保留最新条目，且「全部」视图跨库去重），并为「媒体增删明细」补齐 Emby 封面缓存与懒加载拉取。
- 修复熔断放行删除记录明细为空的问题，按任务实际映射目录根与 GC 配置执行并记录操作明细。
- 修复 Rich HTML 校验器属性解析死循环风险、含中文模板变量时的字节偏移漂移、内置 Emby 预设转译语法断链、`downgrade_rich_html` 闭合 `</span>` 残留、工作台「新建空白」覆盖原模板以及切页/刷新时的前端请求竞态。
- 增强前端部署更新后的 SPA 容错能力：修复 `vite:preloadError` / `ErrorBoundary` 过期 chunk 自动刷新边界与幂等 `GET/HEAD` 瞬时网络错误重试的中止处理。

## [v0.3.2] - 2026-12-15

### 新增
- Web 面板新增统一的骨架屏预设组件（卡片、表格、日志、统计摘要与配置表单），在各核心页面首次加载期间提供一致的占位过渡体验，消除白屏闪烁。

### 修复
- 为 Google Drive HTTP 客户端与 SA 权限配置流程补全 `read_only_lock` 写保护校验，拦截开启只读锁后通过 `PATCH` / `DELETE` 对 Drive 权限发起的任何变更，同时保持 GCP、组织群组与 dry-run 流程不受影响。
- 为 9 个核心配置弹窗（同步任务、存储、网盘、账号、Emby、Rclone、工作流、通知通道及模板等）补充未保存离开拦截（dirty guard）、防连点提交锁与行内校验反馈，防止误关丢失草稿或重复提交。
- 修复 `release.yml` 下载发布归档时 `release-*` 通配符误匹配前端构建产物的问题，将前端中间产物更名为 `web-dist`，避免 Release 附件出现多余的 `index.html`。

### 变更
- 升级内置 `rusqlite` 至 `0.44.0`、`lucide-react` 至 `1.90.0`、`postcss` 至 `8.5.35`，并将 `release.yml` 的 `actions/setup-node` 与 `pnpm/action-setup` 分别升级至 `v7` / `v6`。
- 在 `.github/dependabot.yml` 中忽略无效的 `dtolnay/rust-toolchain` 占位版本号更新。

## [v0.3.1] - 2026-12-15

### 修复
- 修复 Docker Socket 面板自更新在 `POST /containers/create` 返回 `201 Created` 后因等待 Unix Socket EOF 而卡死 30 秒超时的问题；改为按 HTTP `Content-Length` / `Transfer-Encoding: chunked` 帧边界即时返回，并将创建超时放宽至 60 秒。
- 修复 Telegram 自定义模板编辑框因复用单行 `inputCls`（固定 `h-9` 高度）被压扁为两行的问题，改为多行可拉伸代码区并支持光标处插入变量与自动载入当前预设。
- 重构 Telegram 气泡预览为自适应浅色/暗色主题的真实聊天窗口画布（浅色白气泡、暗色柔和石墨、真实气泡宽度与 Emby 模拟海报头图），并修复「消息格式」标签折行。

### 变更
- 发布流水线（`release.yml`）升级为 Linux 优先秒发：`linux-amd64` / `linux-arm64` 与 Linux CI 并行完成后立即公开 Release，`windows-amd64` 与单机 `macos (arm64 + amd64)` 后台异步增补并自动收敛 `SHA256SUMS.txt`。
- `dev` 分支 CI 跳过覆盖率插桩与 Windows 串行并启用 `cancel-in-progress`，日常集成构建耗时缩短至约 3–5 分钟。

## [v0.3.0] - 2026-12-15

### 新增
- 文件管理批量重命名新增「积木模板」可视化编辑器：支持 4 套快捷预设、必填实线块与空值自动省略连接符的虚线可选块、拖拽/按钮调序，以及基于原文件名自动提取字段后的手动参数补充与批量覆盖。
- 批量重命名预览全面升级为原/新双行全宽自动换行与字符级增删高亮，支持长番剧名完整展示与「仅看变更」过滤。
- Telegram 通知系统重构：新增 HTML 富文本排版与 4 套精选预设（精简卡片、完整详情、极简速报、影院画报风）、按事件自定义模板编辑器与实时气泡预览、Emby 播放/TMDB/IMDb 内联按钮、标签栈平衡长文分段、严格 `429 Retry-After` 退避重试、Emby 同季连发防抖聚合、自定义 API 代理与超级群 Topic 线程分流。
- 暗黑模式升级为低眩光柔和石墨（Soft Graphite）配色体系，同步重构移动端运行日志工具栏与双行堆叠日志卡片。
- 系统更新页 Release Notes 新增轻量级安全 Markdown 渲染，告别原始源码展示。

### 修复
- 修复文件管理在云端删除、重命名、批量重命名、同盘移动与跨盘传输视频/目录后未立即同步清理或更新本地 `.strm` 文件的问题。
- 修复手动执行与 Webhook 触发工作流时同步阻塞在 HTTP 连接内，导致关闭浏览器标签页或反代 504 超时中断正在进行的全量拉树任务的问题；现默认后台异步执行并脱离请求生命周期。
- 修复 Telegram 通知双标题重复、暴露内部模式枚举（如 `RealtimeWebhook`）、零值统计项冗余、单层 `Season X` 缺失剧名父目录，以及屏蔽词分号分隔未生效的问题。
- 修复配置保存与测试发送接口在更换 Telegram `api_base_url` 域名时未校验 origin 即保留旧 `bot_token` 的安全边界。

### 变更
- 精简 `docker.yml` 与 `release.yml` 中的重复校验与覆盖率开销，`dev` / 正式发版流水线耗时显著缩短。
- 在 `AGENTS.md` 中确立 `dev -> main` 语义化版本晋升策略与四项发版门禁。

## [v0.2.2] - 2026-12-14

### 新增
- 系统设置「公网域名与 Webhook」新增全局默认 OAuth 回调地址（`server.oauth_redirect_uri`），新建账号与原位重新授权自动继承，支持单次覆盖。
- 后端动态接管配置的同域名 OAuth 回调路径（例如 `/api/auth/callback`），无需手动复制地址栏即可自动完成回跳。
- 预编译发布产物扩展至五个平台：`linux-amd64`、`linux-arm64`、`windows-amd64`、`macos-arm64`、`macos-amd64`，移除文件名中的 `unknown` 字段。

### 修复
- 修复编辑账号时主动切换「只读保护」开关保存后被旧值覆盖的问题，同时保持切换 OAuth 权限范围未完成授权前不提前改写 `read_only_lock`。
- 修复手动换取 OAuth Token（`POST /api/oauth/exchange`）未复用 `state` 对应原始 `pending.draft` 导致的 `redirect_uri_mismatch`，并补充空凭证前置校验。
- 将 Docker Socket 自更新助手的健康检查等待窗口延长至 60s（适配 `HEALTHCHECK --interval=30s`），并拦截并发重复触发。

### 变更
- `ci-checks.yml` 中 `rust-check` / `rust-check-windows` 与 `frontend` 改为并行执行，`docker.yml` 在 `dev` 与标签推送时跳过重复的 `amd64` 烟雾构建。
- 新增 `CHANGELOG.md`、`.github/release.yml` 与 `AGENTS.md`，规范发布流程与自动化变更日志提取。

## [v0.2.1] - 2026-12-14

### 新增
- 新增应用内更新检测与面板自更新：支持 `auto` / `stable` / `dev` 通道、侧边栏版本状态指示与跨通道防 Compose 漂移确认。
- Docker 环境挂载 `/var/run/docker.sock` 支持通过临时自清理助手容器热切换镜像（保留静态 IP、`network_mode: host` 与挂载卷，启动失败自动回滚）；原生二进制支持 `SHA256SUMS.txt` 校验并原子替换；同时兼容 Watchtower HTTP API。
- Emby 手动指定路径刷新支持本地 STRM 路径、STRM 内挂载路径、单视频自动映射 `.strm`、外挂字幕路径、网盘路径、云端 URL 及 Emby 容器路径自动换算。
- 编辑账号重新授权增加 `127.0.0.1` 本地回调快捷选项。

### 修复
- 修复切换 OAuth 网盘权限范围未完成授权即修改 `read_only_lock` 的问题。
- 修复 Windows 环境下 `join_strm_target` 拼接 POSIX 路径混入反斜杠及条件编译未使用导入问题。

## [v0.2.0] - 2026-12-14

### 新增
- 正式发布 AGPL-3.0 开源版本，提供 GHCR 与 Docker Hub 的 `linux/amd64` / `linux/arm64` 双架构镜像及多语言文档。
- 支持对接 Emby StrmAssistant 在增量同步与手动刷新后定向扫描外挂字幕与媒体信息。
- 完善 Telegram 通知（实时 STRM 变动、熔断告警）及单账号自动多流适配。
- 拆分 SQLite WAL 读池、缓存 `AppConfig`、默认启用登录鉴权、引入单飞令牌刷新、前端按需拆包及 SSE 日志断线退避重连。

### 修复
- 修复 Windows 环境下 WAL 关机测试超时与 Linux 增量同步屏障唤醒竞态。
