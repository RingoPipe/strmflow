<div align="center">

<img src="docs/assets/banner.svg" alt="StrmFlow Banner" width="100%" />

<p>
  <a href="README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> · <strong>日本語</strong>
</p>

<p>
  <a href="https://github.com/RingoPipe/strmflow/releases"><img src="https://img.shields.io/github/v/release/RingoPipe/strmflow?style=flat-square&color=059669" alt="Release" /></a>
  <a href="https://github.com/RingoPipe/strmflow/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/RingoPipe/strmflow/ci.yml?branch=main&style=flat-square&label=CI" alt="CI" /></a>
  <a href="https://github.com/RingoPipe/strmflow/actions/workflows/docker.yml"><img src="https://img.shields.io/github/actions/workflow/status/RingoPipe/strmflow/docker.yml?branch=main&style=flat-square&label=Docker%20amd64%2Farm64" alt="Docker" /></a>
  <img src="https://img.shields.io/badge/Rust-1.100%2B-orange?style=flat-square&logo=rust" alt="Rust" />
  <img src="https://img.shields.io/badge/React-18%20%2B%20TypeScript-0284c7?style=flat-square&logo=react" alt="React" />
  <img src="https://img.shields.io/badge/SQLite-WAL%20%E7%B5%84%E3%81%BF%E8%BE%BC%E3%81%BF-0f766e?style=flat-square&logo=sqlite" alt="SQLite" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-AGPL--3.0-blue?style=flat-square" alt="License: AGPL-3.0" /></a>
</p>

<p>
  <strong>Rust + React</strong> で構築された単一バイナリの<strong>クラウドディレクトリツリー増分監視 ＆ <code>.strm</code> オーケストレーションエンジン</strong>。<br/>
  フロントエンドと SQLite WAL インデックスを単一バイナリに統合し、<strong>Google Drive / 共有ドライブ</strong>と <strong>OpenList</strong> クラウドソース、リアルタイム Push Webhook、マルチ SA 並列プール、Emby / Jellyfin + StrmAssistant 外部字幕同期（<code>ffprobe</code> ゼロ）、ビジュアル DAG ワークフローを標準搭載しています。
</p>

</div>

---

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/dashboard-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/dashboard-light.png" />
    <img src="docs/assets/dashboard-light.png" alt="StrmFlow ダッシュボード" width="100%" />
  </picture>
  <sub><em>Emby ライブラリ統計、WebP キャッシュ済みポスターウォール、リアルタイム同期フィード（GitHub ライト/ダークテーマ自動対応）</em></sub>
</div>

---

## 主な機能

| カテゴリ | 機能概要 |
| :--- | :--- |
| **クラウドソース ＆ SA プール** | **Google Drive / 共有ドライブ**と **OpenList** クラウドソースのローカル SQLite WAL ディレクトリツリーを統合管理（OpenList はドライブ単位の QPS/ジッター制御・429 リトライ・接続テスト・メタデータ直接取得に対応）。深いサブフォルダ単位のタスク分割や 4 象限の移動・リネーム・差し替えを正確に処理し、Google Drive では OAuth / Service Account プールによる最小並列スケジューリング、自動並列度キャリブレーション、GCP SA 自動プロビジョニングに対応。 |
| **3 モード同期 ＆ メタデータ管理** | フルツリー同期・ローカルマウント走査（ともに **Dry-Run プレビュー**対応）、API カーソル増分取得（`Changes.List`）、**Google Drive Push Webhook**（自動更新・デバウンス集約）をサポート。欠損メタデータ取得・競合解決・ローカル専用ファイルのアップロード/GC を分離し、ファイル名ステム境界に基づく安全な孤児クリーンアップを実行。 |
| **誤削除防止ガードレール** | フォルダ一括削除時の同名兄弟ディレクトリ検証、保護対象字幕ガード、削除件数・比率の**サーキットブレーカー（手動承認キュー）**を搭載。ローカル SQLite 索引を用いた高速な重複ファイル検出・統合（Google Drive ゴミ箱へ移動するため 30 日間復元可能）。 |
| **メディア連携 ＆ DAG ワークフロー** | **Emby / Jellyfin** リアルタイム更新およびライブラリ STRM 監査ワークベンチに加え、**StrmAssistant** 連携による単話/フォルダ単位の外部字幕同期（**0 `ffprobe`**、Emby 専用）および欠損メディア情報の選択的抽出に対応。**Rclone VFS** / **Alist** キャッシュ更新、Telegram / WeCom / カスタム Webhook 通知、ドラッグ＆ドロップ対応の **DAG ワークフローエディタ**と**ファイルマネージャー**を内蔵。 |

---

## アーキテクチャ

```mermaid
flowchart LR
    subgraph Cloud["クラウドソース (Google Drive / OpenList)"]
        GD_API["Drive API v3<br/>(OAuth / SA 並列プール)"]
        GD_PUSH["Push Webhook<br/>(自動更新 + デバウンス)"]
        OL_API["OpenList API<br/>(QPS/ジッター制御 + メタ直接取得)"]
    end

    subgraph Core["StrmFlow 単一バイナリ (Rust + 組み込み React UI)"]
        TREE["SQLite WAL<br/>ディレクトリツリー ＆ カーソル"]
        SYNC["STRM ＆ 2 段階<br/>メタデータ同期エンジン"]
        GUARD["サーキットブレーカー ＆<br/>重複誤削除ガード"]
        DAG["DAG ワークフロー ＆<br/>ファイルマネージャー"]
        CACHE["WebP ポスター LRU ＆<br/>スナップショットキャッシュ"]
    end

    subgraph Downstream["メディアサーバー ＆ 通知"]
        EMBY["Emby / Jellyfin + StrmAssistant<br/>(更新 ＆ 0-ffprobe 外部字幕)"]
        RCLONE["Rclone VFS / Alist<br/>キャッシュ更新"]
        NOTIFY["Telegram / WeCom /<br/>カスタム Webhook"]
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

## 画面ギャラリー

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/assets/drives-panel.png" alt="ドライブとディレクトリツリー" />
      <br/><sub><b>ドライブ ＆ ディレクトリツリー</b> — Push 監視状態、50-SA プール割り当て、自動並列度調整</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/assets/tasks-panel.png" alt="STRM 同期タスク" />
      <br/><sub><b>STRM 同期タスク</b> — ローカルパス / 302 直リンク両対応、Dry-Run、非同期バックグラウンド実行</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="docs/assets/workflow-dag.png" alt="DAG ワークフローキャンバス" />
      <br/><sub><b>ビジュアル DAG ワークフロー</b> — Cron / Webhook / イベントトリガーによる柔軟なパイプライン構築</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/assets/emby-force-refresh.png" alt="Emby と StrmAssistant 強制更新" />
      <br/><sub><b>Emby ＆ StrmAssistant ワークベンチ</b> — 指定パスの外部字幕同期（0 ffprobe）と選択的メディア情報抽出</sub>
    </td>
  </tr>
</table>

---

## クイックスタート

### 方法 1: Docker / Docker Compose（NAS / VPS 推奨）

`linux/amd64` および `linux/arm64` マルチアーキテクチャイメージを **GHCR**（`ghcr.io/ringopipe/strmflow`）および **Docker Hub**（`ringopipe/strmflow`）へ同時公開しています：

| チャンネル | タグ | 説明 |
| :--- | :--- | :--- |
| **安定版 (Stable)** | `:latest`, `:0.3.3`, `:0.3` | `main` ブランチの正式リリースタグ（本番推奨） |
| **テスト版 (Testing)** | `:dev`, `:dev-<sha>` | `dev` ブランチの CI 通過後に自動公開される最新プレビュー |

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
      - TZ=Asia/Tokyo
      - PUID=1000
      - PGID=1000
      - STRMFLOW_LISTEN=0.0.0.0:8686
      - STRMFLOW_DATA_DIR=/app/data
      - STRMFLOW_ALLOWED_LOCAL_ROOTS=/Media
    volumes:
      - ./data:/app/data
      - /Media:/Media
```

`docker run` で直接起動する場合：

```bash
docker run -d \
  --name strmflow \
  --restart unless-stopped \
  --stop-timeout 30 \
  --security-opt no-new-privileges:true \
  -p 8686:8686 \
  -e TZ=Asia/Tokyo \
  -e STRMFLOW_LISTEN=0.0.0.0:8686 \
  -e STRMFLOW_DATA_DIR=/app/data \
  -v $(pwd)/data:/app/data \
  -v /Media:/Media \
  ghcr.io/ringopipe/strmflow:latest
```

起動後、ブラウザで `http://<サーバーIP>:8686` にアクセスしてください。組み込みの `--healthcheck` プローブや任意マウントを含む完全な構成は [docker-compose.yml](docker-compose.yml) を、環境変数の一覧（`PUID`/`PGID`、`UMASK`、`STRMFLOW_ADMIN_PASSWORD`、`STRMFLOW_METRICS_*`、`STRMFLOW_BLOCK_PRIVATE_OUTBOUND` など）は [USAGE.md](USAGE.md) を参照してください。

### 方法 2: ビルド済み単一バイナリ（Linux / Windows / macOS）

[GitHub Releases](https://github.com/RingoPipe/strmflow/releases) から対象プラットフォームのアーカイブ（`linux-amd64`, `linux-arm64`, `windows-amd64`, `macos-arm64`, `macos-amd64`）と `SHA256SUMS.txt` をダウンロードしてそのまま実行できます（フロントエンドと SQLite を内蔵）。

```bash
# Linux / macOS
chmod +x ./strmflow
./strmflow --listen 0.0.0.0:8686 --data-dir ./data --log-level info
```

```powershell
# Windows PowerShell（デフォルトは 127.0.0.1:8686 のみリッスン）
.\strmflow.exe --listen 0.0.0.0:8686 --data-dir .\data --log-level info
```

### 方法 3: ソースからビルド

```bash
# 1. フロントエンドをビルド（pnpm と web/pnpm-lock.yaml を使用）
cd web && corepack enable && pnpm install --frozen-lockfile && pnpm run build && cd ..

# 2. フロントエンドのカバレッジ ＆ E2E テストを実行（CI と同等）
pnpm --dir web run test:coverage
pnpm --dir web run test:e2e

# 3. Rust リリースバイナリをビルド（LTO + 組み込み SQLite）
cargo build --release --locked
```

補助スクリプト `./build.sh`（Linux / macOS）および `.\build.ps1`（Windows PowerShell）も利用できます。

---

## オブザーバビリティ ＆ セキュリティ

- **ヘルスチェック ＆ トレース**：`GET /healthz`（Liveness）および `GET /readyz`（SQLite 状態・グレースフルシャットダウン対応）。コンテナでは `strmflow --healthcheck` が標準で動作し、全レスポンスで `X-Request-Id` を検証・エコーします。`GET /api/system/status` では非同期ディスクログ健全性（`dropped_log_events`、`disk_log_write_errors`）も取得できます。
- **Prometheus メトリクス**：`GET /metrics`（デフォルトはループバック限定、`STRMFLOW_METRICS_TOKEN` でトークン認証可）。HTTP（`strmflow_http_*`）、Drive API（`strmflow_gdrive_*`）、同期・ワークフロー（`strmflow_sync_*`, `strmflow_workflow_*`）、バックグラウンド・Watch 更新（`strmflow_background_*`, `strmflow_watch_renewals_total`）、非同期ログ（`strmflow_log_*`: `strmflow_log_dropped_events_total`, `strmflow_log_write_errors_total`）、連携（`strmflow_integration_*`）、アクティブジョブ・サーキットブレーカー・大容量メタデータ保護（`strmflow_active_jobs`, `strmflow_pending_*`, `strmflow_circuit_breaker_triggers_total`, `strmflow_oversized_meta_*`）、SSE（`strmflow_sse_*`）、通知（`strmflow_notify_*`）、自己更新（`strmflow_updater_*`）、アーカイブ配信（`strmflow_archive_*`）、SQLite WAL・DB 健全性（`strmflow_sqlite_*`, `strmflow_db_*`）、プロセス稼働時間（`strmflow_process_uptime_seconds`）を出力します。
- **セキュリティ設計**：
  - PBKDF2-HMAC-SHA256 ハッシュ、`HttpOnly; SameSite=Lax` Cookie、CSRF 検証、IP 単位のログインレート制限。
  - 定数時間トークン検証（`subtle`）、設定 API のシークレットマスキング＋同一オリジン保持、SSRF アウトバウンド保護（`STRMFLOW_BLOCK_PRIVATE_OUTBOUND` + 許可リスト）。
  - 非 root コンテナ実行（`PUID`/`PGID`、`docker-entrypoint.sh` が `/app/data`・`/app/logs`・`/Media` の所有権と書き込み権限を検証して権限降格）、ローカル許可ルート境界検証、安全なシンボリックリンク処理。

---

## ブランチ運用 ＆ コントリビューション

- **`main`**：安定版リリースブランチ（`v*` タグのプッシュでマルチアーキテクチャ Docker イメージとバイナリを自動公開）。
- **`dev`**：デフォルトの開発・検証ブランチ。すべての Pull Request は **`dev`** をベースとし、[CONTRIBUTING.md](CONTRIBUTING.md) に従ってください。

---

## ライセンス

[GNU Affero General Public License v3.0 (AGPL-3.0)](LICENSE) の下で公開されています。
