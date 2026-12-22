use super::super::{bad_request_service_err, internal_service_err, ServiceError};
use super::snapshot_validation::{
    ensure_external_sqlite_snapshot_checkpointed, resolve_confined_sqlite_import_path,
    validate_imported_drive_name,
};
use crate::engine::SyncCoordinator;
use crate::models::{CloudNode, DriveRecord};
use chrono::Utc;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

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
