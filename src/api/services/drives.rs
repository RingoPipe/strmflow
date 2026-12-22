use super::{bad_request_service_err, internal_service_err, ServiceError};
use crate::engine::SyncCoordinator;
use crate::models::*;
use chrono::Utc;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub(in crate::api) struct DriveUpdateInput {
    pub account_id: Option<String>,
    pub watch_account_id: Option<String>,
    pub pool_id: Option<String>,
    pub pull_concurrency_mode: Option<String>,
    pub pull_concurrency: Option<usize>,
    pub pull_stream_cap: Option<usize>,
    pub drive_name: Option<String>,
    pub remark: String,
}

pub(in crate::api) struct DriveUpdateOutcome {
    pub drive: DriveRecord,
    pub notice: Option<String>,
}

struct PreparedDriveSettingsUpdate {
    outcome: crate::db::DriveSettingsUpdateOutcome,
    new_acc_name: Option<String>,
    new_watch_acc_name: Option<String>,
    old_watch_acc: Option<GoogleAccount>,
    new_eff_watch_label: Option<String>,
}

async fn prepare_drive_settings_update(
    coord: &SyncCoordinator,
    id: &str,
    req: DriveUpdateInput,
) -> Result<PreparedDriveSettingsUpdate, ServiceError> {
    let id_owned = id.to_string();
    coord
        .db
        .run_blocking_write(
            move |db| -> anyhow::Result<Result<PreparedDriveSettingsUpdate, ServiceError>> {
                let Some(current) = db.get_drive(&id_owned)? else {
                    return Ok(Err(ServiceError::NotFound("网盘不存在".to_string())));
                };

                let mut new_acc_name: Option<String> = None;
                if let Some(new_acc_id) = req
                    .account_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    if new_acc_id != current.account_id {
                        let Some(new_acc) = db.get_account(new_acc_id)? else {
                            return Ok(Err(ServiceError::BadRequest(
                                "目标 Google 账号不存在".to_string(),
                            )));
                        };
                        new_acc_name = Some(new_acc.name);
                    }
                }

                let mut new_watch_acc_name: Option<String> = None;
                if let Some(wid) = req.watch_account_id.as_deref().map(str::trim) {
                    if !wid.is_empty() && wid != current.watch_account_id {
                        let Some(watch_acc) = db.get_account(wid)? else {
                            return Ok(Err(ServiceError::BadRequest(
                                "目标 Webhook 通知账号不存在".to_string(),
                            )));
                        };
                        new_watch_acc_name = Some(watch_acc.name);
                    }
                }

                if let Some(pid) = req.pool_id.as_deref().map(str::trim) {
                    if !pid.is_empty() && db.get_pool(pid)?.is_none() {
                        return Ok(Err(ServiceError::BadRequest("目标号池不存在".to_string())));
                    }
                }

                let settings = crate::db::DriveSettingsUpdate {
                    account_id: req.account_id,
                    watch_account_id: req.watch_account_id,
                    pool_id: req.pool_id,
                    pull_concurrency_mode: req.pull_concurrency_mode,
                    pull_concurrency: req.pull_concurrency,
                    pull_stream_cap: req.pull_stream_cap,
                    drive_name: req.drive_name,
                    remark: req.remark,
                };
                let Some(outcome) = db.update_drive_settings(&id_owned, &settings)? else {
                    return Ok(Err(ServiceError::NotFound("网盘不存在".to_string())));
                };

                let (old_watch_acc, new_eff_watch_label) =
                    if let Some(ref cleared) = outcome.cleared_watch {
                        let old_acc = db.get_account(&cleared.account_id).ok().flatten();
                        let new_eff_id = outcome.drive.effective_watch_account_id().to_string();
                        let label = db
                            .get_account(&new_eff_id)
                            .ok()
                            .flatten()
                            .map(|a| a.name)
                            .unwrap_or(new_eff_id);
                        (old_acc, Some(label))
                    } else {
                        (None, None)
                    };

                Ok(Ok(PreparedDriveSettingsUpdate {
                    outcome,
                    new_acc_name,
                    new_watch_acc_name,
                    old_watch_acc,
                    new_eff_watch_label,
                }))
            },
        )
        .await
        .map_err(bad_request_service_err)?
}

async fn finalize_drive_settings_update(
    coord: &SyncCoordinator,
    prepared: PreparedDriveSettingsUpdate,
) -> DriveUpdateOutcome {
    let PreparedDriveSettingsUpdate {
        outcome,
        new_acc_name,
        new_watch_acc_name,
        old_watch_acc,
        new_eff_watch_label,
    } = prepared;
    let drive = outcome.drive;

    if let Some(acc_name) = new_acc_name {
        coord.emit_log(
            "INFO",
            "Drive",
            format!(
                "网盘 '{}' ({}) 已换绑主账号 -> '{}'",
                outcome.old_drive_name, drive.drive_id, acc_name
            ),
        );
    }

    if drive.watch_account_id.is_empty() && !outcome.old_watch_account_id.is_empty() {
        coord.emit_log(
            "INFO",
            "Drive",
            format!(
                "网盘 '{}' 已清除独立 Push 通知账号（回落跟随主账号）",
                outcome.old_drive_name
            ),
        );
    } else if let Some(watch_name) = new_watch_acc_name {
        coord.emit_log(
            "INFO",
            "Drive",
            format!(
                "网盘 '{}' ({}) 已切换 Webhook/增量通知账号 -> '{}'",
                outcome.old_drive_name, drive.drive_id, watch_name
            ),
        );
    }

    let mut notice: Option<String> = None;
    if let Some(cleared) = outcome.cleared_watch {
        if let Some(old_acc) = old_watch_acc {
            if !cleared.channel_id.is_empty() && !cleared.resource_id.is_empty() {
                if let Err(stop_err) = coord
                    .gdrive
                    .drive()
                    .stop_watch_channel_interactive(
                        &old_acc,
                        &cleared.channel_id,
                        &cleared.resource_id,
                    )
                    .await
                {
                    tracing::warn!(
                        drive_id = %drive.drive_id,
                        channel_id = %cleared.channel_id,
                        error = %stop_err,
                        "Failed to stop previous watch channel after watch account update"
                    );
                }
            }
        }
        let new_label =
            new_eff_watch_label.unwrap_or_else(|| drive.effective_watch_account_id().to_string());
        notice = Some(format!(
            "Push 通知账号已变更为「{}」，原有 Push 通道已停用，请点击「注册Push」以新通知账号重新开启",
            new_label
        ));
    }

    if drive.drive_name != outcome.old_drive_name {
        coord.emit_log(
            "WARN",
            "Drive",
            format!(
                "网盘名称已从 '{}' 修改为 '{}'，目录树根节点名已同步更新，请核对依赖旧前缀的同步任务与 Rclone 映射",
                outcome.old_drive_name, drive.drive_name
            ),
        );
    }

    DriveUpdateOutcome { drive, notice }
}

pub(in crate::api) async fn update_drive_remark_service(
    coord: &SyncCoordinator,
    id: &str,
    req: DriveUpdateInput,
) -> Result<DriveUpdateOutcome, ServiceError> {
    let prepared = prepare_drive_settings_update(coord, id, req).await?;
    Ok(finalize_drive_settings_update(coord, prepared).await)
}

pub(in crate::api) fn resolve_confined_sqlite_import_path(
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

pub(in crate::api) fn sqlite_sidecar_path(db_path: &Path, suffix: &str) -> PathBuf {
    let mut os = db_path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

pub(in crate::api) fn ensure_external_sqlite_snapshot_checkpointed(
    db_path: &Path,
) -> anyhow::Result<()> {
    let wal_path = sqlite_sidecar_path(db_path, "-wal");
    let shm_path = sqlite_sidecar_path(db_path, "-shm");

    match std::fs::symlink_metadata(&wal_path) {
        Ok(meta) => {
            let fname = wal_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("-wal");
            if meta.file_type().is_symlink() || !meta.is_file() {
                anyhow::bail!(
                    "外部 SQLite 快照的 WAL 伴随路径异常（{}）；请先关闭源数据库并清理符号链接或异常伴随文件后再导入",
                    fname
                );
            }
            if meta.len() > 0 {
                anyhow::bail!(
                    "外部 SQLite 快照存在未 checkpoint 的 WAL 文件（{}，{} 字节）；请先对源数据库执行 PRAGMA wal_checkpoint(TRUNCATE) 或正常关闭源数据库后再导入",
                    fname,
                    meta.len()
                );
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            let fname = wal_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("-wal");
            anyhow::bail!(
                "无法检查外部 SQLite 快照的 WAL 伴随文件 ({}): {}",
                fname,
                err
            );
        }
    }

    match std::fs::symlink_metadata(&shm_path) {
        Ok(meta) => {
            let fname = shm_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("-shm");
            if meta.file_type().is_symlink() || !meta.is_file() {
                anyhow::bail!(
                    "外部 SQLite 快照的 SHM 伴随路径异常（{}）；请先关闭源数据库并清理符号链接或异常伴随文件后再导入",
                    fname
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
            let fname = shm_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("-shm");
            anyhow::bail!(
                "无法检查外部 SQLite 快照的 SHM 伴随文件 ({}): {}",
                fname,
                err
            );
        }
    }

    Ok(())
}

pub(in crate::api) fn validate_imported_drive_name(name: &str) -> anyhow::Result<()> {
    let trimmed = name.trim();
    if trimmed.is_empty() || matches!(trimmed, "." | "..") || name.chars().any(|c| c.is_control()) {
        anyhow::bail!(
            "名称 '{}' 不合法（不能为空、'.'/'..' 或包含 NUL/控制字符）",
            name
        );
    }
    Ok(())
}

type ImportedDriveBatch = (Vec<(DriveRecord, Vec<CloudNode>)>, usize);

fn scan_external_sqlite_snapshot(
    raw_sqlite_path: &str,
    import_root: &Path,
    account_id: &str,
    #[cfg(test)] on_sqlite_scan: Option<Box<dyn FnOnce() + Send>>,
) -> anyhow::Result<ImportedDriveBatch> {
    let canonical_path = resolve_confined_sqlite_import_path(raw_sqlite_path, import_root)?;
    ensure_external_sqlite_snapshot_checkpointed(&canonical_path)?;

    // Open strictly read-only without SQLITE_OPEN_CREATE or SQLITE_OPEN_URI.
    // Imported snapshots must already be checkpointed or in rollback journal mode so
    // SQLite does not miss uncheckpointed WAL frames or create sidecar files.
    let src_conn = rusqlite::Connection::open_with_flags(
        &canonical_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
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
            validate_imported_drive_name(&node.name)
                .map_err(|e| anyhow::anyhow!("导入的节点名称不合法 (id={}): {}", node.id, e))?;
        }

        let rec = DriveRecord {
            drive_id: did.clone(),
            account_id: account_id.to_string(),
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
}

async fn commit_imported_drive_trees(
    coord: &SyncCoordinator,
    mut prepared: Vec<(DriveRecord, Vec<CloudNode>)>,
) -> Result<usize, ServiceError> {
    let drives_imported = prepared.len();
    if prepared.is_empty() {
        return Ok(0);
    }

    // Acquire maintenance_lock_for_drive before lock_for_drive in lexicographical drive_id
    // order to match SyncCoordinator's lock hierarchy and avoid AB-BA deadlocks.
    prepared.sort_by(|(a, _), (b, _)| a.drive_id.cmp(&b.drive_id));
    let mut maintenance_guards = Vec::with_capacity(prepared.len());
    for (rec, _) in &prepared {
        maintenance_guards.push(
            coord
                .maintenance_lock_for_drive(&rec.drive_id)
                .lock_owned()
                .await,
        );
    }
    let mut drive_guards = Vec::with_capacity(prepared.len());
    for (rec, _) in &prepared {
        drive_guards.push(coord.lock_for_drive(&rec.drive_id).lock_owned().await);
    }

    let write_res = coord
        .db
        .run_blocking_write(move |db| db.import_drive_trees_atomic(&prepared))
        .await;
    drop(drive_guards);
    drop(maintenance_guards);
    write_res.map_err(internal_service_err)?;

    coord
        .db
        .checkpoint_wal_best_effort("replace_drive_tree", crate::db::BULK_WAL_CHECKPOINT_TIMEOUT)
        .await;
    Ok(drives_imported)
}

pub(in crate::api) struct ImportSqliteTreeInput {
    pub sqlite_path: String,
    pub account_id: String,
    pub import_root: PathBuf,
    pub blocking_fs_semaphore: Arc<tokio::sync::Semaphore>,
    pub fs_timeout: Duration,
}

pub(in crate::api) struct ImportSqliteTreeOutcome {
    pub drives_imported: usize,
    pub nodes_imported: usize,
}

pub(in crate::api) async fn import_existing_sqlite_tree_service(
    coord: &SyncCoordinator,
    input: ImportSqliteTreeInput,
    #[cfg(test)] on_sqlite_scan: Option<Box<dyn FnOnce() + Send>>,
) -> Result<ImportSqliteTreeOutcome, ServiceError> {
    let raw_sqlite_path = input.sqlite_path;
    let import_root = input.import_root;
    let account_id = input.account_id;
    let sem = input.blocking_fs_semaphore;
    let fs_timeout = input.fs_timeout;

    // Hold a single blocking_fs_semaphore permit across path confinement and the external
    // SQLite scan under a bounded timeout, then release it before awaiting any drive locks.
    let read_res = tokio::time::timeout(fs_timeout, async move {
        let fs_permit = sem
            .acquire_owned()
            .await
            .map_err(|_| ServiceError::ServiceUnavailable("文件系统并发队列已关闭".to_string()))?;
        match tokio::task::spawn_blocking(move || -> anyhow::Result<ImportedDriveBatch> {
            let _permit = fs_permit;
            scan_external_sqlite_snapshot(
                &raw_sqlite_path,
                &import_root,
                &account_id,
                #[cfg(test)]
                on_sqlite_scan,
            )
        })
        .await
        {
            Ok(Ok(batch)) => Ok(batch),
            Ok(Err(e)) => Err(bad_request_service_err(e)),
            Err(join_err) => Err(internal_service_err(format!(
                "导入外部快照任务异常: {}",
                join_err
            ))),
        }
    })
    .await;

    let (prepared, total_imported) = match read_res {
        Ok(Ok(batch)) => batch,
        Ok(Err(err)) => return Err(err),
        Err(_) => {
            return Err(ServiceError::GatewayTimeout(format!(
                "导入外部 SQLite 快照超时（{}s）",
                fs_timeout.as_secs().max(1)
            )));
        }
    };

    let drives_imported = commit_imported_drive_trees(coord, prepared).await?;
    coord.emit_log(
        "SUCCESS",
        "Import",
        format!(
            "已从外部快照导入 {} 个共享盘、共 {} 条目录树节点",
            drives_imported, total_imported
        ),
    );
    Ok(ImportSqliteTreeOutcome {
        drives_imported,
        nodes_imported: total_imported,
    })
}
