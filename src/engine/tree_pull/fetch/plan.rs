use crate::engine::lifecycle::ActiveJobGuard;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::DriveRecord;
use std::sync::Arc;

pub(super) fn init_tree_pull_job_control(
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

pub(super) fn build_pooled_pull_plan(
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

#[cfg(test)]
mod tests {
    use super::build_pooled_pull_plan;
    use crate::models::DriveRecord;

    fn sample_drive(is_team_drive: bool, drive_id: &str) -> DriveRecord {
        DriveRecord {
            drive_id: drive_id.to_string(),
            account_id: "acc-1".to_string(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".to_string(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "TestDrive".to_string(),
            remark: String::new(),
            is_team_drive,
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
    fn build_pooled_pull_plan_forces_single_stream_for_personal_or_root_drives() {
        let personal = sample_drive(false, "drv-personal");
        let (plan, _, is_manual, is_continue) = build_pooled_pull_plan(&personal, 8, 2, true);
        assert_eq!(plan.fixed_workers, 1);
        assert_eq!(plan.max_streams, 1);
        assert!(!plan.calibrate);
        assert!(!is_manual);
        assert!(!is_continue);

        let root_drive = sample_drive(true, "root");
        let (root_plan, _, _, _) = build_pooled_pull_plan(&root_drive, 8, 2, false);
        assert_eq!(root_plan.fixed_workers, 1);
        assert_eq!(root_plan.max_streams, 1);
        assert!(!root_plan.calibrate);
    }

    #[test]
    fn build_pooled_pull_plan_covers_manual_continue_fixed_and_auto_modes() {
        // Manual mode clamps pull_concurrency to 1..=eff_cap and disables calibration.
        let mut manual = sample_drive(true, "drv-team");
        manual.pull_concurrency_mode = "manual".to_string();
        manual.pull_stream_cap = 6;
        manual.pull_concurrency = 99;
        let (plan, eff_cap, is_manual, is_continue) = build_pooled_pull_plan(&manual, 4, 2, true);
        assert_eq!(eff_cap, 6);
        assert_eq!(plan.fixed_workers, 6);
        assert_eq!(plan.max_streams, 6);
        assert!(!plan.calibrate);
        assert!(is_manual);
        assert!(!is_continue);

        // Continue-calibrate round re-enables calibrate starting from saved pull_concurrency.
        let mut cont = sample_drive(true, "drv-team");
        cont.pull_stream_cap = 10;
        cont.pull_concurrency = 5;
        let (plan, eff_cap, is_manual, is_continue) = build_pooled_pull_plan(&cont, 4, 2, true);
        assert_eq!(eff_cap, 10);
        assert_eq!(plan.fixed_workers, 5);
        assert!(plan.calibrate);
        assert!(!is_manual);
        assert!(is_continue);

        // Saved pull_concurrency without continue_calibrate runs fixed without calibration.
        let (plan, _, _, is_continue) = build_pooled_pull_plan(&cont, 4, 2, false);
        assert_eq!(plan.fixed_workers, 5);
        assert!(!plan.calibrate);
        assert!(!is_continue);

        // Auto first-time with 1 account starts at 2 (clamped by eff_cap).
        let mut auto_single = sample_drive(true, "drv-team");
        auto_single.pull_stream_cap = 1;
        let (plan, eff_cap, _, _) = build_pooled_pull_plan(&auto_single, 1, 1, false);
        assert_eq!(eff_cap, 1);
        assert_eq!(plan.fixed_workers, 1);
        assert!(plan.calibrate);

        // Auto first-time with many accounts uses (carrier_accounts / 2).clamp(4, 16).
        let auto_many = sample_drive(true, "drv-team");
        let (plan, eff_cap, _, _) = build_pooled_pull_plan(&auto_many, 40, 4, false);
        assert_eq!(plan.fixed_workers, 16.min(eff_cap).max(1));
        assert_eq!(plan.max_streams, eff_cap);
        assert!(plan.calibrate);
    }
}
