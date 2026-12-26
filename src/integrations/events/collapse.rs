use super::BULK_CREATE_COLLAPSE_THRESHOLD;
use crate::models::DownstreamChangeEvent;
use crate::path_utils::{parent_slash_path, AncestorPrefixSet};
use std::collections::{HashMap, HashSet};

pub(super) fn prune_covered_ancestors(
    list: Vec<DownstreamChangeEvent>,
) -> Vec<DownstreamChangeEvent> {
    let mut dir_ancestors = AncestorPrefixSet::new();
    for ev in &list {
        if ev.is_dir && !ev.local_path.is_empty() {
            dir_ancestors.insert(&ev.local_path);
        }
    }
    if dir_ancestors.is_empty() {
        return list;
    }
    list.into_iter()
        .filter(|e| !dir_ancestors.has_strict_ancestor(&e.local_path))
        .collect()
}

pub(super) fn collapse_bulk_creates(
    creates: Vec<DownstreamChangeEvent>,
    protected_set: &HashSet<String>,
) -> Vec<DownstreamChangeEvent> {
    let mut parent_counts: HashMap<String, usize> = HashMap::new();
    for ev in &creates {
        if ev.is_dir {
            continue;
        }
        let p = parent_slash_path(&ev.local_path);
        if !protected_set.contains(&p) {
            *parent_counts.entry(p).or_insert(0) += 1;
        }
    }

    let collapse_parents: HashSet<String> = parent_counts
        .into_iter()
        .filter_map(|(p, cnt)| (cnt >= BULK_CREATE_COLLAPSE_THRESHOLD).then_some(p))
        .collect();
    if collapse_parents.is_empty() {
        return creates;
    }

    let mut emitted: HashSet<String> = HashSet::new();
    let mut collapsed = Vec::with_capacity(creates.len());
    for ev in creates {
        if !ev.is_dir {
            let lp_parent = parent_slash_path(&ev.local_path);
            if collapse_parents.contains(&lp_parent) {
                let cp_parent = if ev.cloud_rel_path.is_empty() {
                    String::new()
                } else {
                    parent_slash_path(&ev.cloud_rel_path)
                };
                if !cp_parent.is_empty() && protected_set.contains(&cp_parent) {
                    collapsed.push(ev);
                    continue;
                }
                if emitted.insert(lp_parent.clone()) {
                    collapsed.push(DownstreamChangeEvent {
                        action: "create".to_string(),
                        media_kind: "folder".to_string(),
                        is_dir: true,
                        cloud_rel_path: cp_parent,
                        local_path: lp_parent,
                        file_size: 0,
                    });
                }
                continue;
            }
        }
        collapsed.push(ev);
    }

    let mut final_creates = Vec::with_capacity(collapsed.len());
    let mut seen_create: HashSet<String> = HashSet::new();
    for ev in collapsed {
        if seen_create.insert(ev.local_path.clone()) {
            final_creates.push(ev);
        }
    }
    prune_covered_ancestors(final_creates)
}
