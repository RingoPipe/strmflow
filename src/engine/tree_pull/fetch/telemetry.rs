use crate::engine::SyncCoordinator;
use crate::models::DriveRecord;

pub(super) fn format_pull_start_log(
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

pub(super) fn format_pull_progress_phase(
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

pub(super) async fn persist_calibrated_concurrency(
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
