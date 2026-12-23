#![warn(clippy::too_many_lines)]

mod emby_notify;
mod execute_fm;
mod execute_inc;
mod fs_move;
mod plan;
mod stash;
mod strm_rewrite;
mod types;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

pub use execute_fm::execute_fm_move_migration;
pub(in crate::engine) use execute_inc::{
    reconcile_incremental_moves_before_plan, stash_incremental_removed_changes,
};
pub use plan::inspect_fm_move_migration;
pub use stash::sweep_expired_move_stashes;
pub use types::{
    CloudMovedItem, FmMoveInspectReq, FmMoveInspectResp, FmMoveMigrationOpts,
    FmMoveMigrationSummary, FmMoveTaskMatch, LocalMoveConflictPolicy, MigratedChangeSet,
    NonTaskStrmMode, MOVE_STASH_DIR_NAME,
};
