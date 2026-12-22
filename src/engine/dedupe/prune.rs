use super::super::SyncCoordinator;
use super::file_exec::acquire_permit_cancellable;
use super::state::{is_dedupe_cancelled, DedupeGraphState, DedupePoolConfig};
use crate::gdrive::PoolCallCtx;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

pub(super) fn run_dedupe_prune_empty_dirs_dry_run(
    control: Option<&JobControl>,
    state: &mut DedupeGraphState,
) {
    let mut empty_by_depth = state.init_empty_dirs_by_depth();
    for _pass in 0..20_000usize {
        if is_dedupe_cancelled(control) {
            break;
        }
        let Some((_max_depth, layer_set)) = empty_by_depth.pop_last() else {
            break;
        };
        if layer_set.is_empty() {
            break;
        }
        for (dpath, did) in layer_set {
            if is_dedupe_cancelled(control) {
                break;
            }
            state.apply_pruned_empty_dir(did, dpath, &mut empty_by_depth);
        }
    }
}

pub(super) async fn run_dedupe_prune_empty_dirs(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    pool: &DedupePoolConfig,
    control: Option<&JobControl>,
    mut state: DedupeGraphState,
) -> Result<DedupeGraphState> {
    if is_dedupe_cancelled(control) {
        return Ok(state);
    }
    let (mut state, mut empty_by_depth) = tokio::task::spawn_blocking(move || {
        let empty_by_depth = state.init_empty_dirs_by_depth();
        (state, empty_by_depth)
    })
    .await
    .map_err(|e| anyhow::anyhow!("扫描空目录列表异常: {}", e))?;

    for _pass in 0..20_000usize {
        if is_dedupe_cancelled(control) {
            break;
        }
        let Some((_max_depth, layer_set)) = empty_by_depth.pop_last() else {
            break;
        };
        let layer: Vec<(String, String)> = layer_set.into_iter().collect();

        let progressed = prune_empty_dir_layer_live(
            coord,
            drive,
            pool,
            control,
            layer,
            &mut empty_by_depth,
            &mut state,
        )
        .await?;
        if !progressed {
            break;
        }
    }
    Ok(state)
}

async fn prune_empty_dir_layer_live(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    pool: &DedupePoolConfig,
    control: Option<&JobControl>,
    layer: Vec<(String, String)>,
    empty_by_depth: &mut BTreeMap<usize, BTreeSet<(String, String)>>,
    state: &mut DedupeGraphState,
) -> Result<bool> {
    let mut progressed = false;
    let sem = Arc::new(Semaphore::new(pool.eff_conc.min(layer.len())));
    let mut join_set = JoinSet::new();
    let apply_result =
        |res: Result<(String, String, Result<(), String>), tokio::task::JoinError>,
         state: &mut DedupeGraphState,
         empty_by_depth: &mut BTreeMap<usize, BTreeSet<(String, String)>>,
         progressed: &mut bool| {
            let (did, dpath, res) = match res {
                Ok(val) => val,
                Err(join_err) => {
                    crate::metrics::record_join_error("dedupe_worker", join_err, Some(coord));
                    return;
                }
            };
            match res {
                Ok(()) => {
                    state.apply_pruned_empty_dir(did, dpath, empty_by_depth);
                    *progressed = true;
                }
                Err(reason) => {
                    state.failed_dirs.insert(did.clone());
                    state
                        .report
                        .errors
                        .push(format!("跳过回收空目录 '{}' ({})：{}", dpath, did, reason));
                }
            }
        };

    for (dpath, did) in layer {
        while let Some(res) = join_set.try_join_next() {
            apply_result(res, state, empty_by_depth, &mut progressed);
        }
        let Some(permit) = acquire_permit_cancellable(&sem, control).await? else {
            break;
        };
        let hub = coord.gdrive.clone();
        let r_accts = pool.read_accts.clone();
        let r_pk = pool.read_pkey.clone();
        let r_strat = pool.read_strat;
        let r_cd = pool.read_cd;
        let w_accts = pool.write_accts.clone();
        let w_pk = pool.write_pkey.clone();
        let w_strat = pool.write_strat;
        let w_cd = pool.write_cd;
        let drv_id = drive.drive_id.clone();
        let is_td = drive.is_team_drive;
        join_set.spawn(async move {
            let _permit = permit;
            let res = match hub
                .pool()
                .has_any_live_child_pooled(
                    PoolCallCtx {
                        candidates: &r_accts,
                        pool_key: &r_pk,
                        strategy: r_strat,
                        cooldown_base_secs: r_cd,
                    },
                    &drv_id,
                    is_td,
                    &did,
                )
                .await
            {
                Ok(true) => Err("云端实查存在未同步子项".to_string()),
                Ok(false) => hub
                    .pool()
                    .trash_file_pooled(&w_accts, &w_pk, w_strat, w_cd, &drv_id, &did)
                    .await
                    .map_err(|e| format!("回收失败: {}", e)),
                Err(e) => Err(format!("校验云端内容失败: {}", e)),
            };
            (did, dpath, res)
        });
    }
    while let Some(res) = join_set.join_next().await {
        apply_result(res, state, empty_by_depth, &mut progressed);
    }
    Ok(progressed)
}

pub(super) async fn refresh_tree_and_reconcile_after_dedupe(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    job_id: Option<&str>,
    maintenance_lock_held: bool,
    ctrl: Option<&JobControl>,
    stopped_msg: &str,
    err_prefix: &str,
) -> Result<Vec<super::super::incremental::PendingTaskDownstream>> {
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

pub(super) async fn run_small_dedupe_catchup(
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

pub(super) async fn notify_dedupe_rclone_hints(
    coord: &SyncCoordinator,
    drive_name: &str,
    rclone_hints: &[crate::integrations::RcloneRefreshHint],
    report: &mut DriveDedupeReport,
) {
    if rclone_hints.is_empty() {
        return;
    }
    if let Ok(cfg) = coord.db.load_config() {
        let rc_logs = coord
            .dispatcher
            .notify_rclone(
                &cfg.rclone_shared_mappings,
                &cfg.rclone_targets,
                rclone_hints,
                true,
            )
            .await;
        for msg in rc_logs {
            coord.emit_log("INFO", "Rclone", msg.clone());
            if report.actions.len() < 320 {
                report.actions.push(DedupeActionItem {
                    kind: "rclone_refresh".into(),
                    path: drive_name.to_string(),
                    node_id: String::new(),
                    detail: msg,
                });
            }
        }
    }
}
