mod dry_run;
mod live;
mod rclone;
mod reconcile;

const MAX_PRUNE_PASSES: usize = 20_000;

pub(super) use dry_run::run_dedupe_prune_empty_dirs_dry_run;
pub(super) use live::run_dedupe_prune_empty_dirs;
pub(super) use rclone::notify_dedupe_rclone_hints;
pub(super) use reconcile::{refresh_tree_and_reconcile_after_dedupe, run_small_dedupe_catchup};
