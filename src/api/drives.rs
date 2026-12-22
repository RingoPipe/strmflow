use super::services::{update_drive_remark_service, DriveUpdateInput};
use super::{bad_request_err, default_true_fn, err_resp, internal_err, ApiResult, ApiState};
use crate::db::{DriveMetadataUpsert, WatchChannelCas};
use crate::models::*;
use axum::{
    extract::{Path as AxumPath, Query, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post, put},
    Json, Router,
};
use chrono::Utc;
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route("/drives", get(list_drives).post(upsert_drive))
        .route("/drives/import-bench-db", post(import_existing_sqlite_tree))
        .route("/drives/:id", put(update_drive_remark).delete(delete_drive))
        .route("/drives/:id/pull-tree", post(trigger_pull_tree))
        .route("/drives/:id/recalibrate", post(recalibrate_drive))
        .route("/drives/:id/incremental", post(trigger_drive_incremental))
        .route(
            "/drives/:id/watch",
            post(register_drive_watch).delete(stop_drive_watch),
        )
        .route("/drives/:id/browse", get(browse_drive_tree))
        .route("/drives/:id/duplicates", get(inspect_drive_duplicates))
        .route("/drives/:id/dedupe", post(run_drive_dedupe))
        .route("/drives/:id/dedupe/start", post(start_drive_dedupe))
}

pub(super) fn public_router() -> Router<ApiState> {
    Router::new().route("/gd-webhook", post(handle_gd_webhook))
}

pub const WEBHOOK_CONFIG_GRACE_WINDOW: Duration = Duration::from_secs(5 * 60);
pub const WEBHOOK_AUTH_REJECT_LOG_INTERVAL: Duration = Duration::from_secs(60);
const WEBHOOK_LOG_CHANNEL_ID_MAX_CHARS: usize = 64;

#[derive(Debug, Clone)]
struct WebhookGraceEntry {
    value: String,
    expires_at: std::time::Instant,
}

#[derive(Default)]
pub struct WebhookGraceState {
    previous_secret: Option<WebhookGraceEntry>,
    previous_path: Option<WebhookGraceEntry>,
    last_auth_reject_log_at: Option<std::time::Instant>,
    suppressed_auth_rejects: u64,
}

impl std::fmt::Debug for WebhookGraceState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebhookGraceState")
            .field(
                "previous_secret",
                &self.previous_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .field("previous_path", &self.previous_path)
            .field("last_auth_reject_log_at", &self.last_auth_reject_log_at)
            .field("suppressed_auth_rejects", &self.suppressed_auth_rejects)
            .finish()
    }
}

fn clamp_log_field(value: &str, max_chars: usize) -> String {
    let mut chars = value.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}...", prefix)
    } else {
        prefix
    }
}

impl WebhookGraceState {
    pub fn record_config_change(
        &mut self,
        prev_path: Option<String>,
        prev_secret: Option<String>,
        ttl: Duration,
    ) {
        self.record_config_change_at(prev_path, prev_secret, std::time::Instant::now(), ttl);
    }

    pub fn record_config_change_at(
        &mut self,
        prev_path: Option<String>,
        prev_secret: Option<String>,
        now: std::time::Instant,
        ttl: Duration,
    ) {
        if ttl.is_zero() {
            return;
        }
        let expires_at = now + ttl;
        if let Some(path) = prev_path.filter(|p| !p.trim().is_empty()) {
            self.previous_path = Some(WebhookGraceEntry {
                value: path,
                expires_at,
            });
        }
        if let Some(secret) = prev_secret {
            let trimmed = secret.trim();
            if !trimmed.is_empty() {
                self.previous_secret = Some(WebhookGraceEntry {
                    value: trimmed.to_string(),
                    expires_at,
                });
            }
        }
    }

    pub fn prune_expired_at(&mut self, now: std::time::Instant) {
        if self
            .previous_path
            .as_ref()
            .is_some_and(|entry| now >= entry.expires_at)
        {
            self.previous_path = None;
        }
        if self
            .previous_secret
            .as_ref()
            .is_some_and(|entry| now >= entry.expires_at)
        {
            self.previous_secret = None;
        }
    }

    pub fn matches_grace_path(&mut self, path: &str) -> bool {
        self.matches_grace_path_at(path, std::time::Instant::now())
    }

    pub fn matches_grace_path_at(&mut self, path: &str, now: std::time::Instant) -> bool {
        self.prune_expired_at(now);
        self.previous_path
            .as_ref()
            .is_some_and(|entry| entry.value == path)
    }

    pub fn matches_grace_secret(&mut self, token: &str) -> bool {
        self.matches_grace_secret_at(token, std::time::Instant::now())
    }

    pub fn matches_grace_secret_at(&mut self, token: &str, now: std::time::Instant) -> bool {
        self.prune_expired_at(now);
        if token.trim().is_empty() {
            return false;
        }
        self.previous_secret
            .as_ref()
            .is_some_and(|entry| constant_time_eq(token.as_bytes(), entry.value.as_bytes()))
    }

    pub fn should_log_auth_reject(&mut self) -> Option<u64> {
        self.should_log_auth_reject_at(std::time::Instant::now(), WEBHOOK_AUTH_REJECT_LOG_INTERVAL)
    }

    pub fn should_log_auth_reject_at(
        &mut self,
        now: std::time::Instant,
        min_interval: Duration,
    ) -> Option<u64> {
        match self.last_auth_reject_log_at {
            Some(last) if now.saturating_duration_since(last) < min_interval => {
                self.suppressed_auth_rejects = self.suppressed_auth_rejects.saturating_add(1);
                None
            }
            _ => {
                let suppressed = self.suppressed_auth_rejects;
                self.suppressed_auth_rejects = 0;
                self.last_auth_reject_log_at = Some(now);
                Some(suppressed)
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct DriveDebounceState {
    pub first_seen: Instant,
    pub last_seen: Instant,
    pub dirty: bool,
    pub worker_active: bool,
}

struct DebounceWorkerGuard {
    webhook_debouncer: Arc<Mutex<HashMap<String, DriveDebounceState>>>,
    drive_id: String,
    armed: bool,
}

impl DebounceWorkerGuard {
    fn new(
        webhook_debouncer: Arc<Mutex<HashMap<String, DriveDebounceState>>>,
        drive_id: String,
    ) -> Self {
        Self {
            webhook_debouncer,
            drive_id,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for DebounceWorkerGuard {
    fn drop(&mut self) {
        if self.armed {
            self.webhook_debouncer.lock().remove(&self.drive_id);
        }
    }
}

#[derive(Deserialize)]
struct CreateDriveReq {
    pub drive_id: String,
    pub account_id: String,
    #[serde(default)]
    pub watch_account_id: String,
    #[serde(default)]
    pub pool_id: String,
    pub drive_name: String,
    #[serde(default)]
    pub remark: String,
    #[serde(default = "default_true_fn")]
    pub is_team_drive: bool,
}

async fn list_drives(State(st): State<ApiState>) -> ApiResult<Vec<DriveRecord>> {
    Ok(Json(st.coord.db.list_drives().await.map_err(internal_err)?))
}

async fn upsert_drive(
    State(st): State<ApiState>,
    Json(req): Json<CreateDriveReq>,
) -> ApiResult<DriveRecord> {
    let rec = st
        .coord
        .db
        .upsert_drive_metadata(DriveMetadataUpsert {
            drive_id: req.drive_id.trim().to_string(),
            account_id: req.account_id.trim().to_string(),
            watch_account_id: req.watch_account_id.trim().to_string(),
            pool_id: req.pool_id.trim().to_string(),
            drive_name: req.drive_name.trim().to_string(),
            remark: req.remark.trim().to_string(),
            is_team_drive: req.is_team_drive,
        })
        .await
        .map_err(internal_err)?;
    Ok(Json(rec))
}

#[derive(Deserialize)]
struct UpdateDriveRemarkReq {
    pub account_id: Option<String>,
    pub watch_account_id: Option<String>,
    pub pool_id: Option<String>,
    pub pull_concurrency_mode: Option<String>,
    pub pull_concurrency: Option<usize>,
    pub pull_stream_cap: Option<usize>,
    pub drive_name: Option<String>,
    pub remark: String,
}

async fn update_drive_remark(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<UpdateDriveRemarkReq>,
) -> ApiResult<serde_json::Value> {
    let outcome = update_drive_remark_service(
        &st.coord,
        &id,
        DriveUpdateInput {
            account_id: req.account_id,
            watch_account_id: req.watch_account_id,
            pool_id: req.pool_id,
            pull_concurrency_mode: req.pull_concurrency_mode,
            pull_concurrency: req.pull_concurrency,
            pull_stream_cap: req.pull_stream_cap,
            drive_name: req.drive_name,
            remark: req.remark,
        },
    )
    .await
    .map_err(|e| e.into_api_error())?;

    Ok(Json(json!({
        "drive": outcome.drive,
        "notice": outcome.notice
    })))
}

pub(super) async fn stop_cleared_watch_targets(
    coord: &crate::engine::SyncCoordinator,
    targets: &[crate::db::ClearedWatchTarget],
) {
    for target in targets {
        crate::engine::clear_watch_renewal_throttle(coord, &target.drive_id);
        if target.watch.channel_id.is_empty() || target.watch.resource_id.is_empty() {
            continue;
        }
        let Some(acc) = target.account.as_ref() else {
            tracing::warn!(
                drive_id = %target.drive_id,
                account_id = %target.watch.account_id,
                channel_id = %target.watch.channel_id,
                "Skipping remote watch channel teardown because owning account record was unavailable"
            );
            continue;
        };
        if let Err(err) = coord
            .gdrive
            .stop_watch_channel_interactive(
                acc,
                &target.watch.channel_id,
                &target.watch.resource_id,
            )
            .await
        {
            tracing::warn!(
                drive_id = %target.drive_id,
                account_id = %acc.id,
                channel_id = %target.watch.channel_id,
                error = %err,
                "Best-effort remote watch channel teardown failed after local cleanup"
            );
        }
    }
}

async fn delete_drive(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let cleared_watch = st.coord.db.delete_drive(&id).await.map_err(internal_err)?;
    crate::engine::clear_watch_renewal_throttle(&st.coord, &id);
    if let Some(target) = cleared_watch {
        stop_cleared_watch_targets(&st.coord, &[target]).await;
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct PullTreeQuery {
    #[serde(default)]
    recalibrate: bool,
    #[serde(default)]
    continue_calibrate: bool,
}

async fn trigger_pull_tree(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<PullTreeQuery>,
) -> ApiResult<serde_json::Value> {
    st.coord
        .db
        .get_drive(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Drive not found"))?;
    if q.recalibrate {
        st.coord
            .db
            .reset_drive_calibration(&id)
            .await
            .map_err(internal_err)?;
    }
    let continue_round = q.continue_calibrate && !q.recalibrate;
    let started = st
        .coord
        .spawn_pull_drive_full_tree_ex(&id, continue_round)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(json!({
        "started": started,
        "recalibrate": q.recalibrate,
        "continue_calibrate": continue_round,
        "message": if started {
            if q.recalibrate {
                "已重置流数并在后台启动快速探顶校对拉树"
            } else if continue_round {
                "已在后台启动下一轮续探：直接从当前已验证流数起步向上探顶"
            } else {
                "全量目录树拉取已在后台启动，可在网盘页或运行日志查看实时进度"
            }
        } else {
            "该网盘已在全量拉取目录树中，请勿重复启动"
        }
    })))
}

async fn recalibrate_drive(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<DriveRecord> {
    let drive = st
        .coord
        .db
        .run_blocking_write(move |db| {
            db.reset_drive_calibration(&id)?;
            db.get_drive(&id)
        })
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Drive not found"))?;
    st.coord.emit_log(
        "INFO",
        "Drive",
        format!(
            "已重置网盘 '{}' 的探顶锁定并发，下次全量拉树将重新自动校对",
            drive.drive_name
        ),
    );
    Ok(Json(drive))
}

#[derive(Deserialize)]
struct DryRunQuery {
    #[serde(default)]
    dry_run: bool,
}

async fn trigger_drive_incremental(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<DryRunQuery>,
) -> ApiResult<Vec<SyncExecutionStats>> {
    st.coord
        .db
        .get_drive(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Drive not found"))?;
    let res = st
        .coord
        .run_drive_incremental_sync(&id, "ManualIncremental", q.dry_run)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(res))
}

async fn register_drive_watch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<DriveRecord> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    if cfg.server.public_url.trim().is_empty() || !cfg.server.public_url.starts_with("https://") {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "注册 Google Drive Webhook 要求在「系统全局设置」填写以 https:// 开头的公网回调域名",
        ));
    }
    let id_for_db = id.clone();
    let (drive_opt, acc_opt) = st
        .coord
        .db
        .run_blocking(move |db| {
            let Some(drive) = db.get_drive(&id_for_db)? else {
                return Ok((None, None));
            };
            let watch_acc_id = drive.effective_watch_account_id().to_string();
            let acc = db.get_account(&watch_acc_id)?;
            Ok((Some(drive), acc))
        })
        .await
        .map_err(internal_err)?;
    let mut drive = drive_opt.ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Drive not found"))?;
    let acc = acc_opt.ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Webhook 通知账号不存在"))?;

    if drive.start_page_token.trim().is_empty() || drive.total_nodes <= 0 {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "请先执行一次「全量拉取目录树」建立本地目录索引后再注册 Google Push 实时通道（空树下开启增量会导致全部文件变成孤儿节点）",
        ));
    }
    let old_channel_id = drive.watch_channel_id.clone();
    let old_resource_id = drive.watch_resource_id.clone();
    let expected_watch_account_id = drive.effective_watch_account_id().to_string();
    let callback = format!(
        "{}/{}",
        cfg.server.public_url.trim_end_matches('/'),
        cfg.server.gd_webhook_path.trim_start_matches('/')
    );
    let reg = st
        .coord
        .gdrive
        .register_watch_channel_interactive(
            &acc,
            &drive.drive_id,
            drive.is_team_drive,
            &drive.start_page_token,
            &callback,
            &cfg.server.gd_webhook_secret,
        )
        .await
        .map_err(internal_err)?;

    let cas_result = st
        .coord
        .db
        .compare_and_swap_watch_channel(WatchChannelCas {
            drive_id: drive.drive_id.clone(),
            expected_channel_id: old_channel_id.clone(),
            expected_resource_id: old_resource_id.clone(),
            expected_watch_account_id,
            new_channel_id: reg.channel_id.clone(),
            new_resource_id: reg.resource_id.clone(),
            new_expiration: Some(reg.expiration_ms),
        })
        .await;

    match cas_result {
        Ok(true) => {
            crate::engine::clear_watch_renewal_throttle(&st.coord, &id);
            drive.watch_channel_id = reg.channel_id;
            drive.watch_resource_id = reg.resource_id;
            drive.watch_expiration = Some(reg.expiration_ms);
        }
        Ok(false) => {
            if !reg.channel_id.is_empty() && !reg.resource_id.is_empty() {
                if let Err(stop_err) = st
                    .coord
                    .gdrive
                    .stop_watch_channel_interactive(&acc, &reg.channel_id, &reg.resource_id)
                    .await
                {
                    tracing::warn!(
                        drive_id = %drive.drive_id,
                        channel_id = %reg.channel_id,
                        error = %stop_err,
                        "Failed to stop orphaned watch channel after CAS conflict"
                    );
                }
            }
            return Err(err_resp(
                StatusCode::CONFLICT,
                "网盘 Push 通道状态已被并发操作变更，请刷新后重试",
            ));
        }
        Err(err) => {
            if !reg.channel_id.is_empty() && !reg.resource_id.is_empty() {
                if let Err(stop_err) = st
                    .coord
                    .gdrive
                    .stop_watch_channel_interactive(&acc, &reg.channel_id, &reg.resource_id)
                    .await
                {
                    tracing::warn!(
                        drive_id = %drive.drive_id,
                        channel_id = %reg.channel_id,
                        error = %stop_err,
                        "Failed to stop leaked watch channel after DB persistence error"
                    );
                }
            }
            return Err(internal_err(err));
        }
    }

    // Stop previous watch channel ONLY AFTER the new channel is registered and persisted
    if !old_channel_id.is_empty()
        && !old_resource_id.is_empty()
        && old_channel_id != drive.watch_channel_id
    {
        if let Err(stop_err) = st
            .coord
            .gdrive
            .stop_watch_channel_interactive(&acc, &old_channel_id, &old_resource_id)
            .await
        {
            tracing::warn!(
                drive_id = %drive.drive_id,
                old_channel_id = %old_channel_id,
                error = %stop_err,
                "Failed to stop replaced watch channel after registration"
            );
        }
    }

    st.coord.emit_log(
        "SUCCESS",
        "WebhookWatch",
        format!(
            "网盘 '{}' 已通过通知账号「{}」成功注册 Google Push 实时通道",
            drive.drive_name, acc.name
        ),
    );
    let drive = st
        .coord
        .db
        .get_drive(&id)
        .await
        .map_err(internal_err)?
        .unwrap_or(drive);
    Ok(Json(drive))
}

async fn stop_drive_watch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<DriveRecord> {
    let id_for_db = id.clone();
    let cleared_opt = st
        .coord
        .db
        .run_blocking_write(move |db| {
            let Some(outcome) = db.clear_drive_watch_channel(&id_for_db)? else {
                return Ok(None);
            };
            let acc = outcome
                .cleared_watch
                .as_ref()
                .and_then(|c| db.get_account(&c.account_id).ok().flatten());
            Ok(Some((outcome.drive, outcome.cleared_watch, acc)))
        })
        .await
        .map_err(internal_err)?;

    let (drive, cleared_watch, acc_opt) =
        cleared_opt.ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Drive not found"))?;
    crate::engine::clear_watch_renewal_throttle(&st.coord, &id);
    if let (Some(cleared), Some(acc)) = (cleared_watch, acc_opt) {
        if !cleared.channel_id.is_empty() && !cleared.resource_id.is_empty() {
            if let Err(stop_err) = st
                .coord
                .gdrive
                .stop_watch_channel_interactive(&acc, &cleared.channel_id, &cleared.resource_id)
                .await
            {
                tracing::warn!(
                    drive_id = %drive.drive_id,
                    channel_id = %cleared.channel_id,
                    error = %stop_err,
                    "Failed to stop Google Drive watch channel"
                );
            }
        }
    }
    Ok(Json(drive))
}

#[derive(Deserialize)]
struct BrowseQuery {
    #[serde(default)]
    parent_id: String,
}

async fn browse_drive_tree(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<BrowseQuery>,
) -> ApiResult<serde_json::Value> {
    let target_pid = if q.parent_id.is_empty() {
        id.clone()
    } else {
        q.parent_id.clone()
    };
    let target_pid_for_db = target_pid.clone();
    let (current_path, children) = st
        .coord
        .db
        .run_blocking(move |db| {
            let current_path = db
                .resolve_node_path(&target_pid_for_db)?
                .unwrap_or_else(|| "/".to_string());
            let children = db.browse_children(&id, &target_pid_for_db)?;
            Ok((current_path, children))
        })
        .await
        .map_err(internal_err)?;
    Ok(Json(json!({
        "parent_id": target_pid,
        "current_path": current_path,
        "items": children
    })))
}

async fn inspect_drive_duplicates(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<DriveDuplicatesSummary> {
    let summary = st
        .coord
        .db
        .run_blocking(move |db| {
            let Some(drive) = db.get_drive(&id)? else {
                return Ok(None);
            };
            let account_read_only = db
                .get_account(&drive.account_id)?
                .map(|a| a.read_only_lock)
                .unwrap_or(true);
            let summary = db.inspect_duplicate_siblings_summary(&id, account_read_only)?;
            Ok(Some(summary))
        })
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Drive not found"))?;
    Ok(Json(summary))
}

async fn run_drive_dedupe(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(opts): Json<DriveDedupeOptions>,
) -> ApiResult<DriveDedupeReport> {
    st.coord
        .db
        .get_drive(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Drive not found"))?;
    let report = st
        .coord
        .reconcile_drive_duplicates(&id, &opts)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(report))
}

async fn start_drive_dedupe(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(opts): Json<DriveDedupeOptions>,
) -> ApiResult<serde_json::Value> {
    st.coord
        .db
        .get_drive(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Drive not found"))?;
    let started = st
        .coord
        .spawn_reconcile_drive_duplicates(&id, opts)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(serde_json::json!({
        "started": started,
        "message": if started {
            "已启动后台批量整合去重任务，可在顶部进度条查看实时进度或随时停止"
        } else {
            "该网盘已有正在运行的批量整合去重任务"
        }
    })))
}

#[derive(Deserialize)]
struct ImportBenchDbReq {
    pub sqlite_path: String,
    pub account_id: String,
}

fn resolve_confined_sqlite_import_path(
    raw_path: &str,
    import_root: &Path,
) -> anyhow::Result<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        anyhow::bail!("SQLite 路径不能为空");
    }
    if trimmed.contains('\0') {
        anyhow::bail!("SQLite 路径包含非法空字节");
    }

    let req_path = Path::new(trimmed);
    if req_path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        anyhow::bail!("SQLite 路径不允许包含相对上级目录遍历 (..)");
    }

    let canonical_root = crate::path_utils::canonicalize_clean(import_root)
        .map_err(|e| anyhow::anyhow!("导入根目录不可用: {}", e))?;

    let candidate = if req_path.is_absolute() {
        req_path.to_path_buf()
    } else {
        let mut joined = canonical_root.clone();
        let mut has_normal = false;
        for component in req_path.components() {
            match component {
                std::path::Component::Normal(seg) => {
                    joined.push(seg);
                    has_normal = true;
                }
                std::path::Component::CurDir => {}
                std::path::Component::Prefix(_)
                | std::path::Component::RootDir
                | std::path::Component::ParentDir => {
                    anyhow::bail!("SQLite 相对路径包含非法路径组件");
                }
            }
        }
        if !has_normal {
            anyhow::bail!("SQLite 路径不能为空");
        }
        joined
    };

    let sym_meta = std::fs::symlink_metadata(&candidate)
        .map_err(|_| anyhow::anyhow!("SQLite 快照文件不存在或不可访问"))?;
    if sym_meta.file_type().is_symlink() || !sym_meta.is_file() {
        anyhow::bail!("仅允许导入位于允许目录内的普通 SQLite 文件（禁止符号链接或目录）");
    }

    let canonical_path = crate::path_utils::canonicalize_clean(&candidate)
        .map_err(|_| anyhow::anyhow!("无法解析 SQLite 快照文件路径"))?;
    if !crate::path_utils::path_strictly_within(&canonical_path, &canonical_root) {
        anyhow::bail!("SQLite 快照文件必须位于允许的导入目录内");
    }

    let meta = std::fs::metadata(&canonical_path)
        .map_err(|_| anyhow::anyhow!("无法读取 SQLite 快照文件元数据"))?;
    if !meta.is_file() {
        anyhow::bail!("SQLite 快照路径不是普通文件");
    }

    let has_valid_ext = canonical_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            e.eq_ignore_ascii_case("db")
                || e.eq_ignore_ascii_case("sqlite")
                || e.eq_ignore_ascii_case("sqlite3")
        })
        .unwrap_or(false);
    if !has_valid_ext {
        anyhow::bail!("仅支持导入 .db / .sqlite / .sqlite3 后缀的 SQLite 快照文件");
    }

    Ok(canonical_path)
}

fn sqlite_sidecar_path(db_path: &Path, suffix: &str) -> std::path::PathBuf {
    let mut os = db_path.as_os_str().to_os_string();
    os.push(suffix);
    std::path::PathBuf::from(os)
}

fn ensure_external_sqlite_snapshot_checkpointed(db_path: &Path) -> anyhow::Result<()> {
    let wal_path = sqlite_sidecar_path(db_path, "-wal");
    let shm_path = sqlite_sidecar_path(db_path, "-shm");

    match std::fs::symlink_metadata(&wal_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_file() {
                anyhow::bail!(
                    "外部 SQLite 快照的 WAL 伴随路径异常（{}）；请先关闭源数据库并清理符号链接或异常伴随文件后再导入",
                    wal_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("-wal")
                );
            }
            if meta.len() > 0 {
                anyhow::bail!(
                    "外部 SQLite 快照存在未 checkpoint 的 WAL 文件（{}，{} 字节）；请先对源数据库执行 PRAGMA wal_checkpoint(TRUNCATE) 或正常关闭源数据库后再导入",
                    wal_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("-wal"),
                    meta.len()
                );
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            anyhow::bail!(
                "无法检查外部 SQLite 快照的 WAL 伴随文件 ({}): {}",
                wal_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("-wal"),
                err
            );
        }
    }

    match std::fs::symlink_metadata(&shm_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_file() {
                anyhow::bail!(
                    "外部 SQLite 快照的 SHM 伴随路径异常（{}）；请先关闭源数据库并清理符号链接或异常伴随文件后再导入",
                    shm_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("-shm")
                );
            }
            if meta.len() > 0 {
                tracing::debug!(
                    shm_bytes = meta.len(),
                    "External SQLite snapshot has a sibling -shm file with an empty or absent -wal file; proceeding with read-only import"
                );
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            anyhow::bail!(
                "无法检查外部 SQLite 快照的 SHM 伴随文件 ({}): {}",
                shm_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("-shm"),
                err
            );
        }
    }

    Ok(())
}

fn validate_imported_drive_name(name: &str) -> anyhow::Result<()> {
    let trimmed = name.trim();
    if trimmed.is_empty() || matches!(trimmed, "." | "..") || name.chars().any(|c| c.is_control()) {
        anyhow::bail!(
            "名称 '{}' 不合法（不能为空、'.'/'..' 或包含 NUL/控制字符）",
            name
        );
    }
    Ok(())
}

async fn import_existing_sqlite_tree(
    State(st): State<ApiState>,
    Json(req): Json<ImportBenchDbReq>,
) -> ApiResult<serde_json::Value> {
    import_existing_sqlite_tree_impl(
        &st,
        req,
        crate::filemanager::BLOCKING_FS_BULK_TIMEOUT,
        #[cfg(test)]
        None,
    )
    .await
}

async fn import_existing_sqlite_tree_impl(
    st: &ApiState,
    req: ImportBenchDbReq,
    fs_timeout: Duration,
    #[cfg(test)] on_sqlite_scan: Option<Box<dyn FnOnce() + Send>>,
) -> ApiResult<serde_json::Value> {
    let raw_sqlite_path = req.sqlite_path.clone();
    let import_root = st.import_root.clone();
    let account_id = req.account_id.clone();
    let sem = Arc::clone(&st.blocking_fs_semaphore);
    type ImportedDriveBatch = (Vec<(DriveRecord, Vec<CloudNode>)>, usize);

    // Hold a single blocking_fs_semaphore permit across path confinement and the external
    // SQLite scan under a bounded timeout, then release it before awaiting any drive locks.
    let read_res = tokio::time::timeout(fs_timeout, async move {
        let fs_permit = sem.acquire_owned().await.map_err(|_| {
            err_resp(
                StatusCode::SERVICE_UNAVAILABLE,
                "blocking fs semaphore closed",
            )
        })?;
        match tokio::task::spawn_blocking(move || -> anyhow::Result<ImportedDriveBatch> {
            let _permit = fs_permit;
            let canonical_path =
                resolve_confined_sqlite_import_path(&raw_sqlite_path, &import_root)?;
            ensure_external_sqlite_snapshot_checkpointed(&canonical_path)?;

            // Open strictly read-only without SQLITE_OPEN_CREATE or SQLITE_OPEN_URI.
            // Imported snapshots must already be checkpointed or in rollback journal mode so
            // SQLite does not miss uncheckpointed WAL frames or create sidecar files.
            let src_conn = rusqlite::Connection::open_with_flags(
                &canonical_path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                    | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            #[cfg(test)]
            if let Some(hook) = on_sqlite_scan {
                hook();
            }

            let mut d_stmt =
                src_conn.prepare("SELECT drive_id, drive_name, start_page_token FROM gd_drives")?;
            let drives: Vec<(String, String, String)> = d_stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<Result<Vec<_>, _>>()?;

            let mut seen_drive_ids: HashSet<&str> = HashSet::with_capacity(drives.len());
            let mut prepared: Vec<(DriveRecord, Vec<CloudNode>)> = Vec::with_capacity(drives.len());
            let mut total_imported = 0usize;
            for (did, dname, tok) in &drives {
                if !seen_drive_ids.insert(did.as_str()) {
                    anyhow::bail!("外部快照包含重复的共享盘 drive_id: {}", did);
                }
                validate_imported_drive_name(dname)
                    .map_err(|e| anyhow::anyhow!("导入的共享盘名称不合法 ({}): {}", did, e))?;

                let mut n_stmt = src_conn.prepare(
                    "SELECT id, parent_id, name, is_dir, size FROM gd_nodes WHERE drive_id = ?1 AND id != ?1",
                )?;
                let nodes: Vec<CloudNode> = n_stmt
                    .query_map([did], |r| {
                        let is_dir = r.get::<_, i64>(3)? != 0;
                        Ok(CloudNode {
                            id: r.get(0)?,
                            drive_id: did.clone(),
                            parent_id: r.get(1)?,
                            name: r.get(2)?,
                            mime_type: if is_dir {
                                "application/vnd.google-apps.folder".into()
                            } else {
                                "application/octet-stream".into()
                            },
                            is_dir,
                            size: r.get(4)?,
                            md5_checksum: String::new(),
                            modified_time: 0,
                            shortcut_target_id: String::new(),
                            shortcut_target_mime: String::new(),
                            trashed: false,
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()?;

                for node in &nodes {
                    validate_imported_drive_name(&node.name).map_err(|e| {
                        anyhow::anyhow!("导入的节点名称不合法 (id={}): {}", node.id, e)
                    })?;
                }

                let rec = DriveRecord {
                    drive_id: did.clone(),
                    account_id: account_id.clone(),
                    watch_account_id: String::new(),
                    pool_id: String::new(),
                    pull_concurrency_mode: "auto".into(),
                    pull_concurrency: 0,
                    pull_stream_cap: 0,
                    pull_calibrated_at: None,
                    drive_name: dname.clone(),
                    remark: String::new(),
                    is_team_drive: true,
                    start_page_token: tok.clone(),
                    watch_channel_id: String::new(),
                    watch_resource_id: String::new(),
                    watch_expiration: None,
                    total_nodes: nodes.len() as i64,
                    last_full_sync_at: Some(Utc::now()),
                    last_inc_sync_at: None,
                };
                total_imported += nodes.len();
                prepared.push((rec, nodes));
            }

            Ok((prepared, total_imported))
        })
        .await
        {
            Ok(Ok(batch)) => Ok(batch),
            Ok(Err(e)) => Err(bad_request_err(e)),
            Err(join_err) => Err(internal_err(anyhow::anyhow!(
                "导入外部快照任务异常: {}",
                join_err
            ))),
        }
    })
    .await;

    let (mut prepared, total_imported) = match read_res {
        Ok(Ok(batch)) => batch,
        Ok(Err(err)) => return Err(err),
        Err(_) => {
            return Err(err_resp(
                StatusCode::GATEWAY_TIMEOUT,
                format!(
                    "导入外部 SQLite 快照超时（{}s）",
                    fs_timeout.as_secs().max(1)
                ),
            ));
        }
    };

    let drives_imported = prepared.len();
    if !prepared.is_empty() {
        // Acquire maintenance_lock_for_drive before lock_for_drive in lexicographical drive_id
        // order to match SyncCoordinator's lock hierarchy and avoid AB-BA deadlocks.
        prepared.sort_by(|(a, _), (b, _)| a.drive_id.cmp(&b.drive_id));
        let mut maintenance_guards = Vec::with_capacity(prepared.len());
        for (rec, _) in &prepared {
            maintenance_guards.push(
                st.coord
                    .maintenance_lock_for_drive(&rec.drive_id)
                    .lock_owned()
                    .await,
            );
        }
        let mut drive_guards = Vec::with_capacity(prepared.len());
        for (rec, _) in &prepared {
            drive_guards.push(st.coord.lock_for_drive(&rec.drive_id).lock_owned().await);
        }

        let write_res = st
            .coord
            .db
            .run_blocking_write(move |db| db.import_drive_trees_atomic(&prepared))
            .await;
        drop(drive_guards);
        drop(maintenance_guards);
        write_res.map_err(internal_err)?;

        st.coord
            .db
            .checkpoint_wal_best_effort(
                "replace_drive_tree",
                crate::db::BULK_WAL_CHECKPOINT_TIMEOUT,
            )
            .await;
    }
    st.coord.emit_log(
        "SUCCESS",
        "Import",
        format!(
            "已从外部快照导入 {} 个共享盘、共 {} 条目录树节点",
            drives_imported, total_imported
        ),
    );
    Ok(Json(json!({
        "drives_imported": drives_imported,
        "nodes_imported": total_imported
    })))
}

pub(super) async fn handle_gd_webhook(
    State(st): State<ApiState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if *st.shutdown_rx.borrow() {
        return StatusCode::SERVICE_UNAVAILABLE;
    }
    let resource_state = headers
        .get("x-goog-resource-state")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let channel_id = headers
        .get("x-goog-channel-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let channel_token = headers
        .get("x-goog-channel-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();

    let cfg = match st.coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(
                "Google Drive webhook failed to load configuration; rejecting request fail-closed: {}",
                err
            );
            return StatusCode::SERVICE_UNAVAILABLE;
        }
    };
    let expected_secret = cfg.server.gd_webhook_secret.trim();
    let token_valid = !expected_secret.is_empty()
        && !channel_token.trim().is_empty()
        && (constant_time_eq(channel_token.as_bytes(), expected_secret.as_bytes())
            || st.webhook_grace.lock().matches_grace_secret(channel_token));
    if !token_valid {
        let suppressed_opt = st.webhook_grace.lock().should_log_auth_reject();
        if let Some(suppressed) = suppressed_opt {
            let clamped_channel_id = clamp_log_field(&channel_id, WEBHOOK_LOG_CHANNEL_ID_MAX_CHARS);
            tracing::warn!(
                channel_id = %clamped_channel_id,
                resource_state = %resource_state,
                token_present = !channel_token.trim().is_empty(),
                suppressed = suppressed,
                "Rejected Google Drive webhook request due to invalid X-Goog-Channel-Token"
            );
            let channel_label = if clamped_channel_id.is_empty() {
                "unknown"
            } else {
                &clamped_channel_id
            };
            let msg = if suppressed > 0 {
                format!(
                    "拒绝了无效的 Google Push 回调请求（X-Goog-Channel-Token 校验失败，channel={}，期间已折叠 {} 次同类告警）",
                    channel_label, suppressed
                )
            } else {
                format!(
                    "拒绝了无效的 Google Push 回调请求（X-Goog-Channel-Token 校验失败，channel={}）",
                    channel_label
                )
            };
            st.coord.emit_log("WARN", "GDWebhook", msg);
        }
        return StatusCode::FORBIDDEN;
    }

    let Ok(Some(drive)) = st.coord.db.find_drive_by_channel(&channel_id).await else {
        // Silently ignore unknown/expired channels without flooding logs
        return StatusCode::NO_CONTENT;
    };

    if resource_state == "sync" {
        st.coord.emit_log(
            "INFO",
            "GDWebhook",
            format!(
                "收到网盘 '{}' Google Push 握手确认信号 (channel={})",
                drive.drive_name, channel_id
            ),
        );
        return StatusCode::OK;
    }

    {
        let now = Instant::now();
        let did = drive.drive_id.clone();
        let should_spawn = {
            let mut map = st.webhook_debouncer.lock();
            if let Some(entry) = map.get_mut(&did) {
                entry.last_seen = now;
                entry.dirty = true;
                if entry.worker_active {
                    false
                } else {
                    entry.first_seen = now;
                    entry.worker_active = true;
                    true
                }
            } else {
                map.insert(
                    did.clone(),
                    DriveDebounceState {
                        first_seen: now,
                        last_seen: now,
                        dirty: true,
                        worker_active: true,
                    },
                );
                true
            }
        };

        st.coord.emit_log(
            "DEBUG",
            "GDWebhook",
            format!(
                "收到网盘 '{}' Webhook 推送 (state={}, 队列状态={})",
                drive.drive_name,
                resource_state,
                if should_spawn {
                    "启动防抖"
                } else {
                    "延长防抖窗口"
                }
            ),
        );

        if should_spawn {
            let st_clone = st.clone();
            let mut shutdown_rx = st.shutdown_rx.clone();
            let guard = DebounceWorkerGuard::new(Arc::clone(&st.webhook_debouncer), did.clone());
            let mut tasks = st.webhook_tasks.lock();
            crate::metrics::reap_join_set_finished(&mut tasks, "webhook", Some(&st.coord));
            tasks.spawn(async move {
                let mut guard = guard;
                loop {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                    let idle_secs = match st_clone.coord.db.load_config() {
                        Ok(cfg_now) => cfg_now.server.debounce_seconds.max(1),
                        Err(err) => {
                            tracing::error!(
                                component = "webhook",
                                kind = "load_config",
                                drive_id = %did,
                                error = %err,
                                "Webhook worker failed to load config; falling back to default debounce settings"
                            );
                            crate::metrics::record_background_error("webhook", "load_config");
                            st_clone.coord.emit_log(
                                "ERROR",
                                "GDWebhook",
                                format!(
                                    "Webhook 防抖器加载配置失败 ({})，将使用默认防抖参数: {}",
                                    did, err
                                ),
                            );
                            ServerConfig::default().debounce_seconds.max(1)
                        }
                    };
                    let idle_target = Duration::from_secs(idle_secs);
                    let max_wait = Duration::from_secs(idle_secs.saturating_mul(3).clamp(30, 180));

                    let (sleep_dur, should_run) = {
                        let mut map = st_clone.webhook_debouncer.lock();
                        let Some(entry) = map.get_mut(&did) else {
                            guard.disarm();
                            break;
                        };
                        let idle_elapsed = entry.last_seen.elapsed();
                        let total_elapsed = entry.first_seen.elapsed();
                        if idle_elapsed >= idle_target || total_elapsed >= max_wait {
                            entry.dirty = false;
                            (Duration::ZERO, true)
                        } else {
                            let rem_idle = idle_target.saturating_sub(idle_elapsed);
                            let rem_max = max_wait.saturating_sub(total_elapsed);
                            (rem_idle.min(rem_max), false)
                        }
                    };

                    if !should_run {
                        let sleep = tokio::time::sleep(sleep_dur.max(Duration::from_millis(100)));
                        tokio::select! {
                            _ = sleep => {}
                            _ = shutdown_rx.wait_for(|&shutting_down| shutting_down) => {
                                break;
                            }
                        }
                        continue;
                    }

                    if *shutdown_rx.borrow() {
                        break;
                    }

                    let shutdown_ctrl = st_clone.coord.shutdown_linked_control();
                    if let Err(e) = st_clone
                        .coord
                        .run_drive_incremental_sync_with_control(
                            &did,
                            "RealtimeWebhook",
                            false,
                            Some(shutdown_ctrl.control()),
                        )
                        .await
                    {
                        if !shutdown_ctrl.control().is_cancelled() {
                            st_clone.coord.emit_log(
                                "ERROR",
                                "GDWebhook",
                                format!("实时增量同步异常 ({}): {}", did, e),
                            );
                        }
                    }

                    if *shutdown_rx.borrow() {
                        break;
                    }

                    let mut map = st_clone.webhook_debouncer.lock();
                    if let Some(entry) = map.get_mut(&did) {
                        if entry.dirty {
                            entry.first_seen = Instant::now();
                            continue;
                        }
                    }
                    map.remove(&did);
                    guard.disarm();
                    break;
                }
            });
        }
    }
    StatusCode::OK
}

#[cfg(test)]
#[path = "tests/drives.rs"]
mod tests;

#[cfg(test)]
mod import_concurrency_tests {
    use super::*;
    use crate::api::build_router;
    use crate::api::test_support::build_test_api_state;
    use axum::body::Body;
    use axum::http::{header, Request};
    use tower::ServiceExt;

    fn create_external_snapshot_db(
        path: &Path,
        allow_duplicate_drive_ids: bool,
        drives: &[(&str, &str, &str)],
        nodes: &[(&str, &str, &str, &str, i64, i64)],
    ) {
        let conn = rusqlite::Connection::open(path).expect("create external snapshot db");
        let drive_id_col = if allow_duplicate_drive_ids {
            "drive_id TEXT NOT NULL"
        } else {
            "drive_id TEXT PRIMARY KEY"
        };
        let schema = format!(
            "PRAGMA journal_mode = DELETE;
             CREATE TABLE gd_drives (
                 {},
                 drive_name TEXT NOT NULL,
                 start_page_token TEXT NOT NULL
             );
             CREATE TABLE gd_nodes (
                 id TEXT NOT NULL,
                 drive_id TEXT NOT NULL,
                 parent_id TEXT NOT NULL,
                 name TEXT NOT NULL,
                 is_dir INTEGER NOT NULL,
                 size INTEGER NOT NULL
             );",
            drive_id_col
        );
        conn.execute_batch(&schema)
            .expect("init external snapshot schema");
        for (drive_id, drive_name, tok) in drives {
            conn.execute(
                "INSERT INTO gd_drives (drive_id, drive_name, start_page_token) VALUES (?1, ?2, ?3)",
                rusqlite::params![drive_id, drive_name, tok],
            )
            .expect("insert drive row");
        }
        for (id, drive_id, parent_id, name, is_dir, size) in nodes {
            conn.execute(
                "INSERT INTO gd_nodes (id, drive_id, parent_id, name, is_dir, size) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![id, drive_id, parent_id, name, is_dir, size],
            )
            .expect("insert node row");
        }
    }

    async fn post_import_bench_db(
        state: ApiState,
        api_token: &str,
        sqlite_path: &str,
        account_id: &str,
    ) -> StatusCode {
        let app = build_router(state);
        let payload = json!({
            "sqlite_path": sqlite_path,
            "account_id": account_id,
        });
        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/drives/import-bench-db")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", api_token))
                    .body(Body::from(payload.to_string()))
                    .expect("build import request"),
            )
            .await
            .expect("dispatch import request");
        resp.status()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_import_sqlite_tree_retains_blocking_fs_semaphore_across_scan() {
        let tmp = tempfile::TempDir::new().unwrap();
        let cfg = AppConfig::default();
        let mut state = build_test_api_state(tmp.path(), &cfg);
        let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
        state.blocking_fs_semaphore = Arc::clone(&bounded_sem);

        let snap_path = state.import_root.join("scan_hold.db");
        create_external_snapshot_db(
            &snap_path,
            false,
            &[("drv-scan", "Scan Drive", "tok-1")],
            &[("n1", "drv-scan", "drv-scan", "movie.mkv", 0, 1024)],
        );

        let (entered_tx, entered_rx) = tokio::sync::oneshot::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let sem_in_hook = Arc::clone(&bounded_sem);

        let state_bg = state.clone();
        let handle = tokio::spawn(async move {
            import_existing_sqlite_tree_impl(
                &state_bg,
                ImportBenchDbReq {
                    sqlite_path: "scan_hold.db".into(),
                    account_id: "acc1".into(),
                },
                Duration::from_secs(5),
                Some(Box::new(move || {
                    assert!(
                        sem_in_hook.try_acquire().is_err(),
                        "blocking_fs_semaphore must stay held during SQLite scan"
                    );
                    let _ = entered_tx.send(());
                    let _ = release_rx.recv();
                })),
            )
            .await
        });

        tokio::time::timeout(Duration::from_secs(2), entered_rx)
            .await
            .expect("import should enter SQLite scan phase")
            .expect("scan entry signal");

        assert!(
            bounded_sem.try_acquire().is_err(),
            "blocking_fs_semaphore must remain unavailable while SQLite scan is in progress"
        );

        release_tx.send(()).unwrap();
        let res = tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .expect("import should complete once scan unblocks")
            .unwrap();
        assert!(res.is_ok(), "import should succeed: {:?}", res);
        assert_eq!(bounded_sem.available_permits(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_import_sqlite_tree_rejects_duplicate_drive_ids() {
        let tmp = tempfile::TempDir::new().unwrap();
        let cfg = AppConfig::default();
        let api_token = cfg.auth.api_token.clone();
        let state = build_test_api_state(tmp.path(), &cfg);

        let snap_path = state.import_root.join("dup_drives.db");
        create_external_snapshot_db(
            &snap_path,
            true,
            &[
                ("drv-dup", "Drive One", "tok-1"),
                ("drv-dup", "Drive Two", "tok-2"),
            ],
            &[("n1", "drv-dup", "drv-dup", "video.mkv", 0, 128)],
        );

        let status = tokio::time::timeout(
            Duration::from_secs(2),
            post_import_bench_db(state.clone(), &api_token, "dup_drives.db", "acc1"),
        )
        .await
        .expect("duplicate drive_id import must not deadlock");
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(state.coord.db.list_drives().await.unwrap().is_empty());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_import_sqlite_tree_waits_for_maintenance_lock_and_releases_semaphore() {
        let tmp = tempfile::TempDir::new().unwrap();
        let cfg = AppConfig::default();
        let api_token = cfg.auth.api_token.clone();
        let mut state = build_test_api_state(tmp.path(), &cfg);
        let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
        state.blocking_fs_semaphore = Arc::clone(&bounded_sem);

        let snap_path = state.import_root.join("maint_lock.db");
        create_external_snapshot_db(
            &snap_path,
            false,
            &[("drv-b", "Drive B", "tok-b"), ("drv-a", "Drive A", "tok-a")],
            &[
                ("na", "drv-a", "drv-a", "a.mkv", 0, 10),
                ("nb", "drv-b", "drv-b", "b.mkv", 0, 20),
            ],
        );

        let held_maint = state
            .coord
            .maintenance_lock_for_drive("drv-a")
            .lock_owned()
            .await;

        let state_bg = state.clone();
        let token_bg = api_token.clone();
        let mut handle = tokio::spawn(async move {
            post_import_bench_db(state_bg, &token_bg, "maint_lock.db", "acc1").await
        });

        assert!(
            tokio::time::timeout(Duration::from_millis(100), &mut handle)
                .await
                .is_err(),
            "import must block while maintenance_lock_for_drive is held"
        );
        assert!(
            state.coord.db.list_drives().await.unwrap().is_empty(),
            "import must not commit drives before acquiring maintenance_lock_for_drive"
        );
        let free_permit = bounded_sem.try_acquire();
        assert!(
            free_permit.is_ok(),
            "blocking_fs_semaphore must be released before awaiting maintenance_lock_for_drive"
        );
        drop(free_permit);

        drop(held_maint);
        let status = tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .expect("import must finish once maintenance_lock_for_drive is released")
            .unwrap();
        assert_eq!(status, StatusCode::OK);
        assert_eq!(state.coord.db.list_drives().await.unwrap().len(), 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_import_sqlite_tree_waits_for_drive_lock_and_releases_semaphore() {
        let tmp = tempfile::TempDir::new().unwrap();
        let cfg = AppConfig::default();
        let api_token = cfg.auth.api_token.clone();
        let mut state = build_test_api_state(tmp.path(), &cfg);
        let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
        state.blocking_fs_semaphore = Arc::clone(&bounded_sem);

        let snap_path = state.import_root.join("drive_lock.db");
        create_external_snapshot_db(
            &snap_path,
            false,
            &[("drv-b", "Drive B", "tok-b"), ("drv-a", "Drive A", "tok-a")],
            &[
                ("na", "drv-a", "drv-a", "a.mkv", 0, 10),
                ("nb", "drv-b", "drv-b", "b.mkv", 0, 20),
            ],
        );

        let held_drive = state.coord.lock_for_drive("drv-b").lock_owned().await;

        let state_bg = state.clone();
        let token_bg = api_token.clone();
        let mut handle = tokio::spawn(async move {
            post_import_bench_db(state_bg, &token_bg, "drive_lock.db", "acc1").await
        });

        assert!(
            tokio::time::timeout(Duration::from_millis(100), &mut handle)
                .await
                .is_err(),
            "import must block while lock_for_drive is held"
        );
        assert!(
            state.coord.db.list_drives().await.unwrap().is_empty(),
            "import must not commit drives before acquiring lock_for_drive"
        );
        let free_permit = bounded_sem.try_acquire();
        assert!(
            free_permit.is_ok(),
            "blocking_fs_semaphore must be released before awaiting lock_for_drive"
        );
        drop(free_permit);

        drop(held_drive);
        let status = tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .expect("import must finish once lock_for_drive is released")
            .unwrap();
        assert_eq!(status, StatusCode::OK);
        assert_eq!(state.coord.db.list_drives().await.unwrap().len(), 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_import_sqlite_tree_concurrent_overlapping_imports_no_deadlock() {
        let tmp = tempfile::TempDir::new().unwrap();
        let cfg = AppConfig::default();
        let api_token = cfg.auth.api_token.clone();
        let state = build_test_api_state(tmp.path(), &cfg);

        let snap_ab = state.import_root.join("snap_ab.db");
        create_external_snapshot_db(
            &snap_ab,
            false,
            &[
                ("drv-a", "Drive A1", "tok-a1"),
                ("drv-z", "Drive Z1", "tok-z1"),
            ],
            &[("n1", "drv-a", "drv-a", "f1.mkv", 0, 10)],
        );
        let snap_za = state.import_root.join("snap_za.db");
        create_external_snapshot_db(
            &snap_za,
            false,
            &[
                ("drv-z", "Drive Z2", "tok-z2"),
                ("drv-a", "Drive A2", "tok-a2"),
            ],
            &[("n2", "drv-z", "drv-z", "f2.mkv", 0, 20)],
        );

        let (s1, s2) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(
                post_import_bench_db(state.clone(), &api_token, "snap_ab.db", "acc1"),
                post_import_bench_db(state.clone(), &api_token, "snap_za.db", "acc1"),
            )
        })
        .await
        .expect("overlapping multi-drive imports must not AB-BA deadlock");

        assert_eq!(s1, StatusCode::OK);
        assert_eq!(s2, StatusCode::OK);
        assert_eq!(state.coord.db.list_drives().await.unwrap().len(), 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_import_sqlite_tree_times_out_when_semaphore_exhausted() {
        let tmp = tempfile::TempDir::new().unwrap();
        let cfg = AppConfig::default();
        let mut state = build_test_api_state(tmp.path(), &cfg);
        let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
        state.blocking_fs_semaphore = Arc::clone(&bounded_sem);

        let held_permit = bounded_sem.clone().acquire_owned().await.unwrap();
        let res = import_existing_sqlite_tree_impl(
            &state,
            ImportBenchDbReq {
                sqlite_path: "unused.db".into(),
                account_id: "acc1".into(),
            },
            Duration::from_millis(80),
            None,
        )
        .await;

        let (status, _) = res.expect_err("exhausted semaphore should time out");
        assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);

        drop(held_permit);
        assert_eq!(bounded_sem.available_permits(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_import_sqlite_tree_rejects_non_empty_wal_sidecar_and_preserves_target() {
        let tmp = tempfile::TempDir::new().unwrap();
        let cfg = AppConfig::default();
        let api_token = cfg.auth.api_token.clone();
        let state = build_test_api_state(tmp.path(), &cfg);

        // Seed an existing target drive to verify failed imports leave target tables unchanged.
        let existing_drive = DriveRecord {
            drive_id: "drv-existing".into(),
            account_id: "acc0".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Existing Target".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok-existing".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        state.coord.db.upsert_drive(&existing_drive).await.unwrap();

        // Create a WAL-mode external snapshot with a multi-dot filename so OsString suffixing
        // is exercised, keeping the connection open so a non-empty -wal sidecar exists.
        let snap_name = "external.v1.db";
        let snap_path = state.import_root.join(snap_name);
        let src_conn = rusqlite::Connection::open(&snap_path).unwrap();
        src_conn
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA wal_autocheckpoint = 0;
                 CREATE TABLE gd_drives (
                     drive_id TEXT PRIMARY KEY,
                     drive_name TEXT NOT NULL,
                     start_page_token TEXT NOT NULL
                 );
                 CREATE TABLE gd_nodes (
                     id TEXT NOT NULL,
                     drive_id TEXT NOT NULL,
                     parent_id TEXT NOT NULL,
                     name TEXT NOT NULL,
                     is_dir INTEGER NOT NULL,
                     size INTEGER NOT NULL
                 );
                 INSERT INTO gd_drives (drive_id, drive_name, start_page_token)
                     VALUES ('drv-wal', 'WalDrive', 'tok-wal');
                 INSERT INTO gd_nodes (id, drive_id, parent_id, name, is_dir, size)
                     VALUES ('n-wal', 'drv-wal', 'drv-wal', 'movie.mkv', 0, 4096);",
            )
            .unwrap();

        let wal_path = sqlite_sidecar_path(&snap_path, "-wal");
        assert!(
            std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0) > 0,
            "external snapshot must have a non-empty -wal sidecar before rejection test"
        );

        let status = post_import_bench_db(state.clone(), &api_token, snap_name, "acc1").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        let drives_after_reject = state.coord.db.list_drives().await.unwrap();
        assert_eq!(drives_after_reject.len(), 1);
        assert_eq!(drives_after_reject[0].drive_id, "drv-existing");

        // Once the source snapshot is checkpointed (0-byte -wal), import succeeds.
        let (busy, _, _): (i64, i64, i64) = src_conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!(busy, 0);
        assert_eq!(
            std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0),
            0
        );
        drop(src_conn);

        let ok_status = post_import_bench_db(state.clone(), &api_token, snap_name, "acc1").await;
        assert_eq!(ok_status, StatusCode::OK);
        assert_eq!(state.coord.db.list_drives().await.unwrap().len(), 2);
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_import_sqlite_tree_rejects_symlinked_wal_and_shm_sidecars() {
        use std::os::unix::fs::symlink;

        let tmp = tempfile::TempDir::new().unwrap();
        let outside = tempfile::TempDir::new().unwrap();
        let outside_empty = outside.path().join("outside_empty.bin");
        std::fs::write(&outside_empty, b"").unwrap();

        let cfg = AppConfig::default();
        let api_token = cfg.auth.api_token.clone();
        let state = build_test_api_state(tmp.path(), &cfg);

        let snap_name = "symlink_sidecar.db";
        let snap_path = state.import_root.join(snap_name);
        {
            let src_conn = rusqlite::Connection::open(&snap_path).unwrap();
            src_conn
                .execute_batch(
                    "CREATE TABLE gd_drives (
                         drive_id TEXT PRIMARY KEY,
                         drive_name TEXT NOT NULL,
                         start_page_token TEXT NOT NULL
                     );
                     CREATE TABLE gd_nodes (
                         id TEXT NOT NULL,
                         drive_id TEXT NOT NULL,
                         parent_id TEXT NOT NULL,
                         name TEXT NOT NULL,
                         is_dir INTEGER NOT NULL,
                         size INTEGER NOT NULL
                     );
                     INSERT INTO gd_drives (drive_id, drive_name, start_page_token)
                         VALUES ('drv-sym', 'SymDrive', 'tok-sym');
                     INSERT INTO gd_nodes (id, drive_id, parent_id, name, is_dir, size)
                         VALUES ('n-sym', 'drv-sym', 'drv-sym', 'clip.mkv', 0, 1024);",
                )
                .unwrap();
        }

        let wal_path = sqlite_sidecar_path(&snap_path, "-wal");
        let shm_path = sqlite_sidecar_path(&snap_path, "-shm");

        // Symlinked -wal pointing to an empty file outside import_root must be rejected.
        symlink(&outside_empty, &wal_path).unwrap();
        let status = post_import_bench_db(state.clone(), &api_token, snap_name, "acc1").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        std::fs::remove_file(&wal_path).unwrap();

        // Dangling symlinked -wal must also be rejected.
        symlink(outside.path().join("missing.wal"), &wal_path).unwrap();
        let status = post_import_bench_db(state.clone(), &api_token, snap_name, "acc1").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        std::fs::remove_file(&wal_path).unwrap();

        // Symlinked -shm pointing outside import_root must be rejected.
        symlink(&outside_empty, &shm_path).unwrap();
        let status = post_import_bench_db(state.clone(), &api_token, snap_name, "acc1").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        std::fs::remove_file(&shm_path).unwrap();

        // Without symlinked sidecars, import succeeds cleanly.
        let ok_status = post_import_bench_db(state.clone(), &api_token, snap_name, "acc1").await;
        assert_eq!(ok_status, StatusCode::OK);
        assert_eq!(state.coord.db.list_drives().await.unwrap().len(), 1);
    }

    #[test]
    fn test_webhook_grace_state_debug_redacts_previous_secret_and_clamps_channel_id() {
        let mut grace = WebhookGraceState::default();
        grace.record_config_change_at(
            Some("/hooks/v1".to_string()),
            Some("super_secret_token_999".to_string()),
            std::time::Instant::now(),
            WEBHOOK_CONFIG_GRACE_WINDOW,
        );
        let debug_output = format!("{:?}", grace);
        assert!(
            debug_output.contains("[REDACTED]"),
            "Debug output must redact previous_secret: {}",
            debug_output
        );
        assert!(
            !debug_output.contains("super_secret_token_999"),
            "Debug output must never expose raw previous_secret: {}",
            debug_output
        );
        assert!(debug_output.contains("/hooks/v1"));

        let short = "ch_short_123";
        assert_eq!(clamp_log_field(short, 64), short);

        let long_ascii = "a".repeat(80);
        let clamped_ascii = clamp_log_field(&long_ascii, 64);
        assert_eq!(clamped_ascii.len(), 67);
        assert!(clamped_ascii.ends_with("..."));

        let long_utf8 = "网".repeat(70);
        let clamped_utf8 = clamp_log_field(&long_utf8, 64);
        assert_eq!(clamped_utf8.chars().count(), 67);
        assert!(clamped_utf8.ends_with("..."));
    }

    #[tokio::test]
    async fn test_delete_drive_endpoint_stops_watch_channel_and_tolerates_remote_failure() {
        use crate::api::build_router;
        use crate::api::test_support::build_test_api_state_with_gdrive_urls;
        use axum::body::Body;
        use axum::http::{header, Request, StatusCode};
        use axum::routing::post;
        use axum::Json as AxumJson;
        use axum::Router;
        use std::sync::atomic::{AtomicBool, Ordering};
        use tower::ServiceExt;

        let stopped_channels: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let fail_remote = Arc::new(AtomicBool::new(false));
        let stopped_clone = stopped_channels.clone();
        let fail_clone = fail_remote.clone();

        let mock_app = Router::new().route(
            "/drive/v3/channels/stop",
            post(move |AxumJson(payload): AxumJson<serde_json::Value>| {
                let stopped = stopped_clone.clone();
                let fail = fail_clone.clone();
                async move {
                    if let (Some(id), Some(res_id)) = (
                        payload.get("id").and_then(|v| v.as_str()),
                        payload.get("resourceId").and_then(|v| v.as_str()),
                    ) {
                        stopped.lock().push((id.to_string(), res_id.to_string()));
                    }
                    if fail.load(Ordering::SeqCst) {
                        StatusCode::INTERNAL_SERVER_ERROR
                    } else {
                        StatusCode::NO_CONTENT
                    }
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, mock_app).await;
        });

        let tmp = tempfile::tempdir().unwrap();
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "drive-del-token".into();
        cfg.server.block_private_outbound = false;
        let base_url = format!("http://{}", addr);
        let state = build_test_api_state_with_gdrive_urls(tmp.path(), &cfg, &base_url, &base_url);

        let acc = GoogleAccount {
            id: "acc-drv-del".into(),
            name: "Drive Owner".into(),
            email: "owner@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rtok".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        };
        state.coord.db.upsert_account(&acc).await.unwrap();
        state
            .coord
            .gdrive
            .seed_test_access_token(&acc.id, "mock-token-drive-del");

        let make_drive = |drive_id: &str, ch: &str, res: &str| DriveRecord {
            drive_id: drive_id.into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            drive_name: format!("Drive {}", drive_id),
            is_team_drive: true,
            start_page_token: "100".into(),
            watch_channel_id: ch.into(),
            watch_resource_id: res.into(),
            watch_expiration: Some(1_900_000_000_000),
            total_nodes: 1,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            remark: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_calibrated_at: None,
            pull_stream_cap: 0,
        };
        state
            .coord
            .db
            .upsert_drive(&make_drive("drv-api-1", "ch-api-1", "res-api-1"))
            .await
            .unwrap();
        state
            .coord
            .db
            .upsert_drive(&make_drive("drv-api-2", "ch-api-2", "res-api-2"))
            .await
            .unwrap();

        let app = build_router(state.clone());

        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri("/api/drives/drv-api-1")
                    .header(header::AUTHORIZATION, "Bearer drive-del-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(state
            .coord
            .db
            .get_drive("drv-api-1")
            .await
            .unwrap()
            .is_none());
        assert_eq!(
            *stopped_channels.lock(),
            vec![("ch-api-1".to_string(), "res-api-1".to_string())]
        );

        // Remote stop_watch_channel failure must not block drive deletion.
        fail_remote.store(true, Ordering::SeqCst);
        let resp2 = app
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri("/api/drives/drv-api-2")
                    .header(header::AUTHORIZATION, "Bearer drive-del-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp2.status(), StatusCode::OK);
        assert!(state
            .coord
            .db
            .get_drive("drv-api-2")
            .await
            .unwrap()
            .is_none());
        assert_eq!(
            *stopped_channels.lock(),
            vec![
                ("ch-api-1".to_string(), "res-api-1".to_string()),
                ("ch-api-2".to_string(), "res-api-2".to_string()),
            ]
        );

        server_handle.abort();
    }
}
