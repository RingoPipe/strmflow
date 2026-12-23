use super::super::state::{is_dedupe_cancelled, DedupeGraphState, DirMergeTarget, MovedChild};
use super::helpers::{
    active_group_ids, collect_secondary_children, record_dir_merge_success, MAX_DIR_MERGE_PASSES,
};
use crate::job_control::JobControl;

pub(in crate::engine::dedupe) fn run_dedupe_merge_dirs_dry_run(
    control: Option<&JobControl>,
    state: &mut DedupeGraphState,
) {
    let mut work = state.init_dir_merge_work();
    let mut passes = 0usize;
    while passes < MAX_DIR_MERGE_PASSES {
        if is_dedupe_cancelled(control) {
            break;
        }
        let Some((_depth, ppath, name, pid)) = work.worklist.pop_first() else {
            break;
        };
        let mut ids = active_group_ids(&work, state, &pid, &name);
        if ids.len() <= 1 {
            continue;
        }
        passes += 1;

        let group_path = format!("{}/{}", ppath.trim_end_matches('/'), name);
        state.sort_dir_merge_candidates(&mut ids);

        let primary_id = ids[0].clone();
        let secondary_ids: Vec<String> = ids[1..].to_vec();
        let mut merged_any_secondary = false;
        let target = DirMergeTarget {
            pid: &pid,
            name: &name,
            group_path: &group_path,
            primary_id: &primary_id,
        };

        for sec_id in secondary_ids {
            if is_dedupe_cancelled(control) {
                break;
            }
            let sec_children = collect_secondary_children(state, &sec_id);
            for child in sec_children {
                let child_path = format!("{}/{}", target.group_path, child.name);
                state.apply_moved_child(
                    MovedChild {
                        id: child.id,
                        name: child.name,
                        is_dir: child.is_dir,
                        path: child_path,
                    },
                    &sec_id,
                    target.primary_id,
                    &mut work,
                );
            }

            state.finalize_merged_secondary_dir(&target, sec_id, &mut work);
            merged_any_secondary = true;
        }

        if merged_any_secondary {
            record_dir_merge_success(state, group_path, primary_id);
        }
    }
}
