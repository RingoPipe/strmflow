use super::super::state::{is_dedupe_cancelled, DedupeGraphState};
use super::super::{dir_merge, file_plan, prune};
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::{CloudNode, DriveDedupeOptions, DriveDedupeReport, DriveRecord};

pub(super) fn execute_dedupe_dry_run(
    drive: &DriveRecord,
    nodes_vec: Vec<CloudNode>,
    opts: &DriveDedupeOptions,
    control: Option<&JobControl>,
) -> (DriveDedupeReport, Vec<RcloneRefreshHint>) {
    let mut state = DedupeGraphState::new(drive, nodes_vec, opts);

    if opts.merge_duplicate_dirs && !is_dedupe_cancelled(control) {
        dir_merge::run_dedupe_merge_dirs_dry_run(control, &mut state);
    }

    if !is_dedupe_cancelled(control) {
        let (mut planned_file_ops, planned_removed_ids) =
            file_plan::plan_duplicate_file_ops(opts, control, &mut state);
        if opts.clean_zero_byte_files && !is_dedupe_cancelled(control) {
            file_plan::plan_standalone_zero_byte_ops(
                &planned_removed_ids,
                &mut planned_file_ops,
                &mut state,
            );
        }
        for op in planned_file_ops {
            if is_dedupe_cancelled(control) {
                break;
            }
            state.apply_file_op_success(op);
        }
    }

    if opts.clean_empty_dirs && !is_dedupe_cancelled(control) {
        prune::run_dedupe_prune_empty_dirs_dry_run(control, &mut state);
    }

    if is_dedupe_cancelled(control) {
        state.push_action(
            "cancelled",
            drive.drive_name.clone(),
            String::new(),
            "整合任务已手动停止，已完成的操作已保留并同步刷新 Rclone".to_string(),
        );
    }

    state.report.remaining_duplicate_groups = state.count_remaining_duplicate_groups();
    (state.report, state.rclone_hints)
}
