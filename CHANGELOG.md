# Changelog

All notable changes to **StrmFlow** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [v0.2.2] - 2026-12-14

### ✨ 新功能 (Features)
- **全局默认 OAuth 回调地址与动态路径接管**：系统设置「公网域名与 Webhook」新增「默认 OAuth 回调地址」，新建账号与原位重新授权自动继承且支持单次覆盖；后端自动接管配置的自定义回调路径（例如 `/api/auth/callback` 兼容旧 `gd-webhook` 客户端），免 404 自动回跳完成授权。
- **全平台 Release 产物与规范命名**：发布产物覆盖 `linux-amd64`、`linux-arm64`、`windows-amd64`、`macos-arm64`、`macos-amd64` 五大平台，移除文件名中的 `unknown` 字段，并由 `CHANGELOG.md` 自动生成结构化 Release 说明。

### 🐛 问题修复 (Bug Fixes)
- 修复「编辑账号」中主动拨动「只读保护」开关保存时不生效的问题，同时保留「仅切换 OAuth 权限范围未完成授权时不提前改写 `read_only_lock`」的保护。
- 修复「远程换取 Token / 手动完成更新」（`POST /api/oauth/exchange`）丢弃 `state` 对应原始 `pending.draft` 导致弹窗重开后 `redirect_uri_mismatch` 的问题，并补充空凭证前置校验。
- 延长 Docker Socket 自更新助手健康检查等待窗口至 60s（匹配 `HEALTHCHECK --interval=30s`），并增加活跃助手防重入检测，避免连续触发导致的容器名残留。

### ⚡ 工程与 CI 优化 (CI & Engineering)
- `ci-checks.yml` 中 `rust-check` / `rust-check-windows` 与 `frontend` 并行启动，不再空等前端构建；`docker.yml` 在 `dev` 与 `v*` 推送时跳过重复的 `amd64` 烟雾构建。
- 新增项目级 `AGENTS.md` 与 `.github/release.yml`，统一分支流、提交规范与发版门禁。

## [v0.2.1] - 2026-12-14

### ✨ 新功能 (Features)
- **应用内更新检测与面板自更新**：
  - 新增「系统设置 → 版本与系统更新」及侧边栏实时版本徽标（有新版本时提示绿点），支持 `auto` / `stable` / `dev` 通道与跨通道防 Compose/Dockge 漂移确认。
  - 原生二进制支持 GitHub Release + `SHA256SUMS.txt` 校验并原子替换；Docker 环境挂载 `/var/run/docker.sock` 后自动拉取镜像并通过临时自清理助手容器热切换（保留静态 IP、`network_mode: host` 与挂载，启动失败自动回滚），同时兼容 Watchtower HTTP API 与手动命令模式。
- **Emby 手动指定路径刷新多格式兼容**：支持本地 STRM 路径、STRM 内挂载路径（如 `/mnt/media/...`）、单个视频文件自动映射 `.strm`、外挂字幕直通、网盘路径、云端 URL（含 URL 解码）及 Emby 容器路径自动换算。
- **OAuth 重新授权体验优化**：新增 `127.0.0.1 本地回调` 快捷按钮与 `redirect_uri_mismatch` 提示。

### 🐛 问题修复 (Bug Fixes)
- 修复 OAuth 编辑弹窗切换网盘权限范围尚未完成 Google 授权时提前篡改账号只读状态的问题。
- 修复 Windows 环境下 `join_strm_target` 拼接 POSIX 路径混入反斜杠及未使用导入告警。

## [v0.2.0] - 2026-12-14

### ✨ 新功能 (Features)
- **首个正式双架构镜像与多语言开源版本**：采用 AGPL-3.0 协议，发布 GHCR 与 Docker Hub `linux/amd64` + `linux/arm64` 双架构镜像及多语言 README。
- **Emby 外挂字幕精准同步 & 首页海报加速**：支持对接神医插件（StrmAssistant）针对增量/手动刷新的条目定向提取外挂字幕与媒体信息。
- **Telegram 通知与迁移能力增强**：完善实时 STRM 变动通知、熔断告警与单账号自动多流适配。
- **大规模工程加固与性能优化**：拆分 SQLite WAL 读池、缓存 `AppConfig`、默认开启鉴权防误暴露、完善单飞令牌刷新、前端包体拆分、SSE 日志断线退避重连及全量无障碍/安全审计。

### 🐛 问题修复 (Bug Fixes)
- 修复 Windows NTFS CI 环境下 WAL 关机测试超时与 Linux 增量同步屏障唤醒竞态。
