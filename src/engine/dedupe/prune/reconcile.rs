use crate::engine::incremental::PendingTaskDownstream;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::{DriveRecord, SyncTask};
use anyhow::Result;

pub(in crate::engine::dedupe) async fn refresh_tree_and_reconcile_after_dedupe(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    job_id: Option<&str>,
    maintenance_lock_held: bool,
    ctrl: Option<&JobControl>,
    stopped_msg: &str,
    err_prefix: &str,
) -> Result<Vec<PendingTaskDownstream>> {
    match coord
        .pull_drive_full_tree_two_phase_with_control(
            &drive.drive_id,
            job_id,
            false,
            true,
            maintenance_lock_held,
            ctrl,
        )
        .await
    {
        Ok(Some(outcome)) => {
            let cfg = coord.db.load_config()?;
            let tasks: Vec<SyncTask> = coord
                .db
                .list_tasks()
                .await?
                .into_iter()
                .filter(|t| t.enabled && t.drive_id == drive.drive_id)
                .collect();
            match coord
                .reconcile_tasks_after_tree_rebuild(&drive.drive_id, outcome, tasks, &cfg, ctrl)
                .await
            {
                Ok((_, _, pd)) => Ok(pd),
                Err(e) => {
                    coord.emit_log(
                        "WARN",
                        "Dedupe",
                        format!(
                            "网盘 '{}' 整合后多任务本地对账未完成（游标已暂缓推进）: {}",
                            drive.drive_name, e
                        ),
                    );
                    Ok(Vec::new())
                }
            }
        }
        Ok(None) => {
            coord.emit_log("WARN", "Dedupe", stopped_msg);
            Ok(Vec::new())
        }
        Err(e) => {
            coord.emit_log("WARN", "Dedupe", format!("{}: {}", err_prefix, e));
            Ok(Vec::new())
        }
    }
}

pub(in crate::engine::dedupe) async fn run_small_dedupe_catchup(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
) -> Result<()> {
    let sd = coord.shutdown_linked_control();
    let has_token = coord
        .db
        .get_drive(&drive.drive_id)
        .await
        .ok()
        .flatten()
        .is_some_and(|d| !d.start_page_token.trim().is_empty());
    if has_token {
        if let Err(e) = coord
            .run_drive_incremental_sync_with_job(
                &drive.drive_id,
                "DedupeCatchup",
                false,
                None,
                Some(sd.control()),
            )
            .await
        {
            coord.emit_log(
                "WARN",
                "Dedupe",
                format!(
                    "网盘 '{}' 整合后增量同步追平未完成（将在下轮增量自动补齐）: {}",
                    drive.drive_name, e
                ),
            );
        }
        return Ok(());
    }
    let stopped_msg = format!(
        "网盘 '{}' 整合后全量目录树刷新已停止（可手动执行一次拉取目录树）",
        drive.drive_name
    );
    let err_prefix = format!(
        "网盘 '{}' 整合后全量目录树刷新未完成（可手动执行一次拉取目录树）",
        drive.drive_name
    );
    let pending = refresh_tree_and_reconcile_after_dedupe(
        coord,
        drive,
        None,
        false,
        Some(sd.control()),
        &stopped_msg,
        &err_prefix,
    )
    .await?;
    if !pending.is_empty() {
        coord.dispatch_pending_downstream(pending).await;
    }
    Ok(())
}
