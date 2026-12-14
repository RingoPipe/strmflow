# Changelog

All notable changes to StrmFlow are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
