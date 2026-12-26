mod cross_drive;
mod local_apply;
mod reconcile;
mod stash_removed;

use crate::engine::overlay::{IncrementalApplySnapshot, ResolvedCloudChange};

pub(in crate::engine) use reconcile::reconcile_incremental_moves_before_plan;
pub(in crate::engine) use stash_removed::stash_incremental_removed_changes;

fn has_surviving_sibling(
    ch: &ResolvedCloudChange,
    apply_snapshot: &IncrementalApplySnapshot,
) -> bool {
    !ch.old_parent_id.is_empty()
        && !ch.old_name.is_empty()
        && apply_snapshot
            .surviving_siblings
            .get(&(
                ch.old_parent_id.clone(),
                ch.old_name.clone(),
                ch.file_id.clone(),
            ))
            .copied()
            .unwrap_or(false)
}
