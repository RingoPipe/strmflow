# StrmFlow (v0.1.0)

**StrmFlow** 是使用 **Rust + React (SaaS UI)** 重写并深度融合的一体化 **云盘目录树增量监控与智能 `.strm` 生成引擎**，单文件内嵌前后端与 SQLite WAL 高速树引擎，无需外部依赖。

---

## 核心特性

1. **共享网盘底座 + 任意深层子文件夹监控**
   - 同一共享盘在本地仅维护一份 SQLite 目录树与 `StartPageToken`，多任务按子目录（或整盘）零额外 API 开销精准分流。
   - 完整处理子文件夹监控下的 **四象限出入边界**（库外→库外、库外→库内级联展开、库内→库外整目录加速删除、库内→库内改名与同名洗版刷新）。
2. **三大同步与监控机制**
   - **全量同步**：支持 `API 目录树秒级对齐` 与 `本地挂载目录遍历` 双模式（均支持 **Dry-Run 模拟演练预览**）。
   - **API 游标增量追赶 (`Changes.List`)**：无公网 IP 环境可按分钟级定时轮询，每次仅耗 1~2 次请求、毫秒级捕获增删改。
   - **GD Push Webhook 实时推送**：保留 6 天自动续期、防抖聚合，并内置低频兜底巡检确保 100% 零漏包。
3. **双阶段元数据管理（3 开关真值表 + 5 层级多版本配对回收）**
   - **视频存活期**：解耦 `缺失下载`、`两边冲突策略（网盘覆盖 / 保留本地 / 本地回传 / 按时间最新）` 与 `本地单边多出策略（删本地 / 保留本地 / 仅跟随网盘明确删除事件 / 自动按白名单上传回传网盘）`。
   - **视频消亡期**：严格按文件名茎边界（防 `E01` 误杀 `E010`）执行单版本专属清理、多版本共享前缀引用计数清理、季/剧集公共资产级联回收。
4. **整目录删除 `O(1)` 直删加速 + 同名重复保护 + 防炸库安全熔断**
   - 网盘删除整个文件夹时，经 **无同名存活兄弟文件夹校验、防炸库阈值校验、无本地未托管/受保护文件校验** 后直接 `remove_dir_all`，并向 Rclone / Emby / 下游 Webhook 聚合投递 **单条文件夹级事件**。
5. **全生态下游联动与 Emby 强制刷新台**
   - Emby 支持 STRM 与元数据双触发刷新，并提供**无需生成任何 STRM 即可随时按路径反查 `ItemId` 强刷封面/NFO** 的独立工作台；
   - 支持 Rclone VFS 真同步刷新、Alist 302 目录缓存联动刷新、以及带 HMAC 签名或兼容 CloudDrive2 模板的通用下游 Webhook。

---

## 部署方式一：单文件二进制直接运行（Windows / Linux / macOS）

### 1. 编译单文件发布包（前端资源自动内嵌进二进制）
```bash
# 1) 构建前端静态产物
cd web && pnpm install && pnpm run build && cd ..

# 2) 编译 Rust Release 单文件（已开启 LTO 与符号裁剪）
cargo build --release
```
编译产物：
- Windows：`target\release\strmflow.exe`
- Linux：`target/release/strmflow`

### 2. 启动运行
```powershell
# Windows PowerShell 启动（默认监听 http://0.0.0.0:8686，数据存于 ./data/strmflow.db）
.\strmflow.exe --listen 0.0.0.0:8686 --data-dir .\data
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

### 1. 使用 `docker-compose.yml` 一键构建启动
```bash
docker compose up -d --build
```

### 2. 或直接使用 `docker run`
```bash
docker build -t strmflow:latest .

docker run -d \
  --name strmflow \
  --restart unless-stopped \
  -p 8686:8686 \
  -e TZ=Asia/Shanghai \
  -v $(pwd)/data:/app/data \
  -v /Media:/Media \
  strmflow:latest
```

启动后浏览器访问 `http://<服务器IP>:8686` 即可进入可视化控制台。
