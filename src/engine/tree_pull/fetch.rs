use super::super::lifecycle::ActiveJobGuard;
use super::super::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::Result;
use std::sync::Arc;

pub(super) async fn fetch_drive_tree_pages_controlled(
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

fn init_tree_pull_job_control(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    existing_job_id: Option<&str>,
    parent_ctrl: Option<&JobControl>,
) -> (Option<ActiveJobGuard>, String, Arc<JobControl>) {
    let owned_job_guard = if existing_job_id.is_none() {
        let g = coord.begin_job(
            "tree_pull",
            &drive.drive_id,
            &drive.drive_name,
            "全量拉取目录树",
            "正在从 Google Drive 拉取节点列表...",
        );
        if let Some(p) = parent_ctrl {
            p.link_child(&g.control());
        }
        Some(g)
    } else {
        None
    };
    let job_id = existing_job_id
        .map(str::to_string)
        .or_else(|| owned_job_guard.as_ref().map(|g| g.id().to_string()))
        .unwrap_or_default();
    let ctrl = coord
        .get_job_control(&job_id)
        .unwrap_or_else(|| Arc::new(JobControl::new()));
    if let Some(p) = parent_ctrl {
        p.link_child(&ctrl);
    }
    (owned_job_guard, job_id, ctrl)
}

fn build_pooled_pull_plan(
    drive: &DriveRecord,
    carrier_accounts: usize,
    carrier_projects: usize,
    continue_calibrate: bool,
) -> (crate::gdrive::PooledPullPlan, usize, bool, bool) {
    let rec_cap = crate::gdrive::recommended_tree_stream_cap(carrier_accounts, carrier_projects);
    let hard_cap = crate::gdrive::hard_tree_stream_cap(carrier_accounts);
    let eff_cap = if drive.pull_stream_cap > 0 {
        drive.pull_stream_cap.clamp(1, hard_cap)
    } else {
        rec_cap
    };
    let is_manual = drive.pull_concurrency_mode == "manual";
    let is_continue_round = continue_calibrate && !is_manual && drive.pull_concurrency > 0;
    let pull_plan = if !drive.is_team_drive || drive.drive_id == "root" {
        crate::gdrive::PooledPullPlan {
            fixed_workers: 1,
            max_streams: 1,
            calibrate: false,
        }
    } else if is_manual {
        crate::gdrive::PooledPullPlan {
            fixed_workers: drive.pull_concurrency.clamp(1, eff_cap),
            max_streams: eff_cap,
            calibrate: false,
        }
    } else if is_continue_round {
        crate::gdrive::PooledPullPlan {
            fixed_workers: drive.pull_concurrency.clamp(1, eff_cap),
            max_streams: eff_cap,
            calibrate: true,
        }
    } else if drive.pull_concurrency > 0 {
        crate::gdrive::PooledPullPlan {
            fixed_workers: drive.pull_concurrency.clamp(1, eff_cap),
            max_streams: eff_cap,
            calibrate: false,
        }
    } else {
        let start_streams = if carrier_accounts <= 1 {
            2
        } else {
            (carrier_accounts / 2).clamp(4, 16)
        }
        .min(eff_cap)
        .max(1);
        crate::gdrive::PooledPullPlan {
            fixed_workers: start_streams,
            max_streams: eff_cap,
            calibrate: true,
        }
    };
    (pull_plan, eff_cap, is_manual, is_continue_round)
}

fn format_pull_start_log(
    drive: &DriveRecord,
    pull_plan: &crate::gdrive::PooledPullPlan,
    carrier_accounts: usize,
    carrier_projects: usize,
    is_manual: bool,
    is_continue_round: bool,
) -> String {
    if pull_plan.calibrate {
        format!(
            "开始拉取网盘 '{}' ({}) 全量目录树（{}：从 {} 流起步，上限 {} 流 · 载体 {} 号 / {} 项目）...",
            drive.drive_name,
            drive.drive_id,
            if is_continue_round {
                "分轮续探校对"
            } else {
                "自动快速探顶校对"
            },
            pull_plan.fixed_workers,
            pull_plan.max_streams,
            carrier_accounts,
            carrier_projects
        )
    } else if pull_plan.fixed_workers > 1 {
        format!(
            "开始拉取网盘 '{}' ({}) 全量目录树（{} {} 流，上限 {} 流 · 载体 {} 号 / {} 项目）...",
            drive.drive_name,
            drive.drive_id,
            if is_manual {
                "手动指定"
            } else {
                "已锁定"
            },
            pull_plan.fixed_workers,
            pull_plan.max_streams,
            carrier_accounts,
            carrier_projects
        )
    } else {
        format!(
            "开始拉取网盘 '{}' ({}) 全量目录树（单流）...",
            drive.drive_name, drive.drive_id
        )
    }
}

fn format_pull_progress_phase(
    page: usize,
    cnt: usize,
    cur_workers: usize,
    is_calibrating: bool,
) -> String {
    if is_calibrating && cur_workers > 1 {
        format!(
            "已拉取 {} 页（累计 {} 条节点 · 探顶中 {} 流）",
            page, cnt, cur_workers
        )
    } else if cur_workers > 1 {
        format!(
            "已拉取 {} 页（累计 {} 条节点 · {} 流并发）",
            page, cnt, cur_workers
        )
    } else {
        format!("已拉取 {} 页（累计 {} 条节点）", page, cnt)
    }
}

async fn persist_calibrated_concurrency(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    cal_w: usize,
    calibration_finalized: bool,
    eff_cap: usize,
) {
    if let Err(e) = coord
        .db
        .save_drive_calibrated_concurrency(&drive.drive_id, cal_w, calibration_finalized)
        .await
    {
        coord.emit_log(
            "WARN",
            "TreeSync",
            format!("保存网盘 '{}' 探顶流数失败: {}", drive.drive_name, e),
        );
    } else if calibration_finalized {
        coord.emit_log(
            "SUCCESS",
            "TreeSync",
            format!(
                "[{}] 探顶校对完成：已最终锁定最优流数 {} 流（后续拉树直接满速起跑，可随时手动修改或重新校对）",
                drive.drive_name, cal_w
            ),
        );
    } else {
        coord.emit_log(
            "SUCCESS",
            "TreeSync",
            format!(
                "[{}] 本轮探顶到达 {} 流时整盘已拉完（尚未触顶，上限 {} 流）：已先按 {} 流保底生效；若对当前耗时满意可直接沿用，想继续提速可点击「继续探顶」从 {} 流起步",
                drive.drive_name, cal_w, eff_cap, cal_w, cal_w
            ),
        );
    }
}
