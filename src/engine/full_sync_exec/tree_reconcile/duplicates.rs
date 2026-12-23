use super::super::state::{FullTreeReconcileOutcome, SubtreeDuplicateIndex, TreeReconcileCtx};
use crate::db::Database;
use crate::models::{CloudNode, DuplicateStrmConflict, DuplicateStrmPolicy};
use std::collections::HashMap;
use std::path::Path;

pub(super) fn build_subtree_duplicate_index(
    subtree_items: &[(CloudNode, String)],
) -> SubtreeDuplicateIndex {
    enum GroupSlot {
        Single(String, String),
        Multi(Vec<(String, String)>),
    }
    fn insert_slot(
        map: &mut HashMap<(String, String), GroupSlot>,
        key: (String, String),
        id: String,
        rp: String,
    ) {
        match map.entry(key) {
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(GroupSlot::Single(id, rp));
            }
            std::collections::hash_map::Entry::Occupied(mut o) => match o.get_mut() {
                GroupSlot::Multi(vec) => vec.push((id, rp)),
                GroupSlot::Single(prev_id, prev_rp) => {
                    let first = (std::mem::take(prev_id), std::mem::take(prev_rp));
                    *o.get_mut() = GroupSlot::Multi(vec![first, (id, rp)]);
                }
            },
        }
    }
    let mut parent_of: HashMap<String, String> = HashMap::with_capacity(subtree_items.len());
    let mut dir_groups: HashMap<(String, String), GroupSlot> = HashMap::new();
    let mut file_groups: HashMap<(String, String), GroupSlot> = HashMap::new();
    for (n, rp) in subtree_items {
        parent_of.insert(n.id.clone(), n.parent_id.clone());
        let key = (
            n.parent_id.clone(),
            Database::sanitize_drive_segment(&n.name),
        );
        if n.is_dir {
            insert_slot(&mut dir_groups, key, n.id.clone(), rp.clone());
        } else {
            insert_slot(&mut file_groups, key, n.id.clone(), rp.clone());
        }
    }
    let mut dup_dir_by_id: HashMap<String, (String, usize)> = HashMap::new();
    for slot in dir_groups.into_values() {
        if let GroupSlot::Multi(entries) = slot {
            let cnt = entries.len();
            for (id, rp) in entries {
                dup_dir_by_id.insert(id, (rp, cnt));
            }
        }
    }
    let mut dup_file_by_id: HashMap<String, (String, usize)> = HashMap::new();
    for slot in file_groups.into_values() {
        if let GroupSlot::Multi(entries) = slot {
            let cnt = entries.len();
            for (id, rp) in entries {
                dup_file_by_id.insert(id, (rp, cnt));
            }
        }
    }
    SubtreeDuplicateIndex {
        parent_of,
        dup_dir_by_id,
        dup_file_by_id,
    }
}

pub(super) fn should_skip_duplicate_conflict(
    ctx: &TreeReconcileCtx,
    node: &CloudNode,
    rel_path: &str,
    sp: &Path,
    dup_index: &SubtreeDuplicateIndex,
    out: &mut FullTreeReconcileOutcome,
) -> bool {
    let mut dup_reason: Option<(&'static str, String, usize)> = None;
    let mut cur_parent = node.parent_id.as_str();
    let mut hop_guard = 0usize;
    while !cur_parent.is_empty() && cur_parent != ctx.root_folder_id && hop_guard < 64 {
        hop_guard += 1;
        if let Some((dir_rel, cnt)) = dup_index.dup_dir_by_id.get(cur_parent) {
            dup_reason = Some(("duplicate_dir", dir_rel.clone(), *cnt));
        }
        match dup_index.parent_of.get(cur_parent) {
            Some(next_p) => cur_parent = next_p.as_str(),
            None => break,
        }
    }
    if dup_reason.is_none() {
        if let Some((file_rel, cnt)) = dup_index.dup_file_by_id.get(&node.id) {
            dup_reason = Some(("duplicate_file", file_rel.clone(), *cnt));
        }
    }
    let Some((kind, target, count)) = dup_reason else {
        return false;
    };
    if sp.exists() {
        return false;
    }
    let skipped = ctx.duplicate_policy == DuplicateStrmPolicy::Skip;
    if out.duplicate_conflicts.len() < ctx.conflict_room {
        out.duplicate_conflicts.push(DuplicateStrmConflict {
            rel_path: rel_path.to_string(),
            conflict_kind: kind.to_string(),
            conflict_target: target,
            duplicate_count: count,
            skipped,
        });
    }
    if skipped && out.sample_actions.len() < ctx.sample_room {
        out.sample_actions
            .push(format!("[跳过重名冲突] {}", rel_path));
    }
    skipped
}
