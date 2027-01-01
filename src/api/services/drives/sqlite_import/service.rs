use super::super::super::{bad_request_service_err, internal_service_err, ServiceError};
use super::commit::commit_imported_drive_trees;
use super::scanner::{scan_external_sqlite_snapshot, ImportedDriveBatch};
use crate::engine::SyncCoordinator;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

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
    if coord.is_shutting_down() {
        return Err(ServiceError::ServiceUnavailable("服务正在关闭".to_string()));
    }
    let raw_sqlite_path = input.sqlite_path;
    let import_root = input.import_root;
    let account_id = input.account_id;
    let sem = input.blocking_fs_semaphore;
    let fs_timeout = input.fs_timeout;
    let shutdown_rx = coord.shutdown_rx();

    // Hold a single blocking_fs_semaphore permit across path confinement and the external
    // SQLite scan under a bounded timeout, then release it before awaiting any drive locks.
    let read_res = tokio::time::timeout(fs_timeout, async move {
        let fs_permit = sem
            .acquire_owned()
            .await
            .map_err(|_| ServiceError::ServiceUnavailable("文件系统并发队列已关闭".to_string()))?;
        if *shutdown_rx.borrow() {
            return Err(ServiceError::ServiceUnavailable("服务正在关闭".to_string()));
        }
        match tokio::task::spawn_blocking(move || -> Result<ImportedDriveBatch, ServiceError> {
            let _permit = fs_permit;
            if *shutdown_rx.borrow() {
                return Err(ServiceError::ServiceUnavailable("服务正在关闭".to_string()));
            }
            scan_external_sqlite_snapshot(
                &raw_sqlite_path,
                &import_root,
                &account_id,
                #[cfg(test)]
                on_sqlite_scan,
            )
            .map_err(bad_request_service_err)
        })
        .await
        {
            Ok(Ok(batch)) => Ok(batch),
            Ok(Err(err)) => Err(err),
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
