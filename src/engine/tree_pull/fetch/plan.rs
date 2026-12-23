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
