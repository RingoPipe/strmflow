use super::plan::{build_pooled_pull_plan, init_tree_pull_job_control};
use super::telemetry::{
    format_pull_progress_phase, format_pull_start_log, persist_calibrated_concurrency,
};
use crate::engine::lifecycle::ActiveJobGuard;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::{CloudNode, DriveRecord, GoogleAccount};
use anyhow::Result;

pub(in crate::engine::tree_pull) async fn fetch_drive_tree_pages_controlled(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    acc: &GoogleAccount,
    existing_job_id: Option<&str>,
    continue_calibrate: bool,
    parent_ctrl: Option<&JobControl>,
) -> Result<Option<(String, Vec<CloudNode>, String, Option<ActiveJobGuard>)>> {
    let (owned_job_guard, job_id, ctrl) =
        init_tree_pull_job_control(coord, drive, existing_job_id, parent_ctrl);

    let prev_total = (drive.total_nodes > 0).then_some(drive.total_nodes as usize);
    coord.update_job_progress(
        &job_id,
        "正在从 Google Drive 拉取节点列表...",
        0,
        prev_total,
    );

    let (pool_accounts, pool_key, pool_strategy, _legacy_conc, cooldown_base) =
        coord.resolve_drive_read_pool(drive, acc).await;
    let carrier_accounts = pool_accounts.iter().filter(|a| a.enabled).count().max(1);
    let carrier_projects = crate::gdrive::count_distinct_projects(&pool_accounts);
    let (pull_plan, eff_cap, is_manual, is_continue_round) = build_pooled_pull_plan(
        drive,
        carrier_accounts,
        carrier_projects,
        continue_calibrate,
    );

    coord.emit_log(
        "INFO",
        "TreeSync",
        format_pull_start_log(
            drive,
            &pull_plan,
            carrier_accounts,
            carrier_projects,
            is_manual,
            is_continue_round,
        ),
    );

    let hub = coord.clone();
    let dname = drive.drive_name.clone();
    let jid_cb = job_id.clone();
    let hub_log = coord.clone();
    let dname_log = drive.drive_name.clone();

    let pulled = coord
        .gdrive
        .tree()
        .pull_full_drive_tree_pooled(
            acc,
            &pool_accounts,
            crate::gdrive::ShardedPullConfig {
                pool_key,
                drive_id: drive.drive_id.clone(),
                is_team_drive: drive.is_team_drive,
                strategy: pool_strategy,
                plan: pull_plan,
                cooldown_base_secs: cooldown_base,
                control: Some(ctrl),
            },
            crate::gdrive::ShardedPullCallbacks {
                on_progress: move |page, cnt, cur_workers, is_calibrating| {
                    let phase_msg =
                        format_pull_progress_phase(page, cnt, cur_workers, is_calibrating);
                    hub.update_job_progress(&jid_cb, phase_msg, cnt, prev_total);
                    if page == 1 || page % 25 == 0 {
                        hub.emit_log(
                            "INFO",
                            "TreeSync",
                            format!("[{}] 已拉取 {} 页（累计 {} 条节点）", dname, page, cnt),
                        );
                    }
                },
                on_calibration_log: move |msg| {
                    hub_log.emit_log("INFO", "TreeSync", format!("[{}] {}", dname_log, msg));
                },
            },
        )
        .await?;

    match pulled {
        Some(res) => {
            if let Some(cal_w) = res.calibrated_workers {
                persist_calibrated_concurrency(
                    coord,
                    drive,
                    cal_w,
                    res.calibration_finalized,
                    eff_cap,
                )
                .await;
            }
            Ok(Some((res.start_token, res.nodes, job_id, owned_job_guard)))
        }
        None => {
            coord.emit_log(
                "WARN",
                "TreeSync",
                format!(
                    "网盘 '{}' 全量拉取已手动停止，原有目录树与游标保持不变",
                    drive.drive_name
                ),
            );
            Ok(None)
        }
    }
}
