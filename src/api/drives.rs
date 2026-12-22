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
use std::collections::HashMap;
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

async fn delete_drive(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    st.coord.db.delete_drive(&id).await.map_err(internal_err)?;
    crate::engine::clear_watch_renewal_throttle(&st.coord, &id);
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
        .register_watch_channel(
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
                let _ = st
                    .coord
                    .gdrive
                    .stop_watch_channel(&acc, &reg.channel_id, &reg.resource_id)
                    .await;
            }
            return Err(err_resp(
                StatusCode::CONFLICT,
                "网盘 Push 通道状态已被并发操作变更，请刷新后重试",
            ));
        }
        Err(err) => {
            if !reg.channel_id.is_empty() && !reg.resource_id.is_empty() {
                let _ = st
                    .coord
                    .gdrive
                    .stop_watch_channel(&acc, &reg.channel_id, &reg.resource_id)
                    .await;
            }
            return Err(internal_err(err));
        }
    }

    // Stop previous watch channel ONLY AFTER the new channel is registered and persisted
    if !old_channel_id.is_empty()
        && !old_resource_id.is_empty()
        && old_channel_id != drive.watch_channel_id
    {
        let _ = st
            .coord
            .gdrive
            .stop_watch_channel(&acc, &old_channel_id, &old_resource_id)
            .await;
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
            let _ = st
                .coord
                .gdrive
                .stop_watch_channel(&acc, &cleared.channel_id, &cleared.resource_id)
                .await;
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
    let raw_sqlite_path = req.sqlite_path.clone();
    let import_root = st.import_root.clone();
    let fs_permit = Arc::clone(&st.blocking_fs_semaphore)
        .acquire_owned()
        .await
        .map_err(|_| {
            err_resp(
                StatusCode::SERVICE_UNAVAILABLE,
                "blocking fs semaphore closed",
            )
        })?;
    let canonical_path = tokio::task::spawn_blocking(move || {
        let _permit = fs_permit;
        resolve_confined_sqlite_import_path(&raw_sqlite_path, &import_root)
    })
    .await
    .map_err(|e| internal_err(anyhow::anyhow!("sqlite import path check failed: {}", e)))?
    .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e))?;

    let account_id = req.account_id.clone();
    type ImportedDriveBatch = (Vec<(DriveRecord, Vec<CloudNode>)>, usize);
    let (prepared, total_imported) = tokio::task::spawn_blocking(
        move || -> anyhow::Result<ImportedDriveBatch> {
            // Open strictly read-only without SQLITE_OPEN_CREATE or SQLITE_OPEN_URI.
            // Imported snapshots should be closed or in rollback journal mode so SQLite
            // does not need to create WAL/SHM sidecar files.
            let src_conn = rusqlite::Connection::open_with_flags(
                &canonical_path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                    | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            let mut d_stmt =
                src_conn.prepare("SELECT drive_id, drive_name, start_page_token FROM gd_drives")?;
            let drives: Vec<(String, String, String)> = d_stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<Result<Vec<_>, _>>()?;

            let mut prepared: Vec<(DriveRecord, Vec<CloudNode>)> = Vec::with_capacity(drives.len());
            let mut total_imported = 0usize;
            for (did, dname, tok) in &drives {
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
        },
    )
    .await
    .map_err(|e| internal_err(anyhow::anyhow!("导入外部快照任务异常: {}", e)))?
    .map_err(bad_request_err)?;

    let drives_imported = prepared.len();
    if !prepared.is_empty() {
        st.coord
            .db
            .run_blocking_write(move |db| {
                for (rec, nodes) in &prepared {
                    db.upsert_drive(rec)?;
                    db.replace_drive_tree(rec, nodes)?;
                }
                Ok(())
            })
            .await
            .map_err(internal_err)?;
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
    if expected_secret.is_empty()
        || channel_token.trim().is_empty()
        || !constant_time_eq(channel_token.as_bytes(), expected_secret.as_bytes())
    {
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
