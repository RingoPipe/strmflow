use super::super::state::{is_dedupe_cancelled, DedupeGraphState};
use super::MAX_PRUNE_PASSES;
use crate::job_control::JobControl;

pub(in crate::engine::dedupe) fn run_dedupe_prune_empty_dirs_dry_run(
    control: Option<&JobControl>,
    state: &mut DedupeGraphState,
) {
    let mut empty_by_depth = state.init_empty_dirs_by_depth();
    for _pass in 0..MAX_PRUNE_PASSES {
        if is_dedupe_cancelled(control) {
            break;
        }
        let Some((_max_depth, layer_set)) = empty_by_depth.pop_last() else {
            break;
        };
        if layer_set.is_empty() {
            continue;
        }
        for (dpath, did) in layer_set {
            if is_dedupe_cancelled(control) {
                break;
            }
            state.apply_pruned_empty_dir(did, dpath, &mut empty_by_depth);
        }
    }
}
