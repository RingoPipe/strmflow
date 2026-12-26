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

#[cfg(test)]
mod tests {
    use super::{
        format_pull_progress_phase, format_pull_start_log, persist_calibrated_concurrency,
    };
    use crate::db::Database;
    use crate::engine::SyncCoordinator;
    use crate::gdrive::{GoogleDriveHub, PooledPullPlan};
    use crate::integrations::IntegrationDispatcher;
    use crate::models::DriveRecord;

    fn sample_drive() -> DriveRecord {
        DriveRecord {
            drive_id: "drv-tel".to_string(),
            account_id: "acc-1".to_string(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".to_string(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "TelDrive".to_string(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        }
    }

    #[test]
    fn format_pull_logs_and_progress_cover_all_modes() {
        let drive = sample_drive();

        let cal_plan = PooledPullPlan {
            fixed_workers: 4,
            max_streams: 12,
            calibrate: true,
        };
        assert!(format_pull_start_log(&drive, &cal_plan, 6, 2, false, false)
            .contains("自动快速探顶校对"));
        assert!(
            format_pull_start_log(&drive, &cal_plan, 6, 2, false, true).contains("分轮续探校对")
        );

        let multi_plan = PooledPullPlan {
            fixed_workers: 6,
            max_streams: 12,
            calibrate: false,
        };
        assert!(
            format_pull_start_log(&drive, &multi_plan, 6, 2, true, false).contains("手动指定 6 流")
        );
        assert!(
            format_pull_start_log(&drive, &multi_plan, 6, 2, false, false).contains("已锁定 6 流")
        );

        let single_plan = PooledPullPlan {
            fixed_workers: 1,
            max_streams: 1,
            calibrate: false,
        };
        assert!(format_pull_start_log(&drive, &single_plan, 1, 1, false, false).contains("单流"));

        assert!(format_pull_progress_phase(3, 150, 4, true).contains("探顶中 4 流"));
        assert!(format_pull_progress_phase(3, 150, 4, false).contains("4 流并发"));
        let single_phase = format_pull_progress_phase(3, 150, 1, false);
        assert!(single_phase.contains("已拉取 3 页"));
        assert!(!single_phase.contains("并发"));
    }

    #[tokio::test]
    async fn persist_calibrated_concurrency_records_finalized_and_provisional_logs() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("telemetry.db")).unwrap();
        let drive = sample_drive();
        db.upsert_drive(&drive).await.unwrap();
        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        persist_calibrated_concurrency(&coord, &drive, 8, false, 16).await;
        assert!(coord
            .get_buffered_logs()
            .iter()
            .any(|ev| ev.level == "SUCCESS" && ev.message.contains("继续探顶")));

        coord.clear_buffered_logs();
        persist_calibrated_concurrency(&coord, &drive, 10, true, 16).await;
        assert!(coord
            .get_buffered_logs()
            .iter()
            .any(|ev| ev.level == "SUCCESS" && ev.message.contains("已最终锁定最优流数 10 流")));

        let saved = db.get_drive(&drive.drive_id).await.unwrap().unwrap();
        assert_eq!(saved.pull_concurrency, 10);

        coord.shutdown_log_writer().await;
    }
}
