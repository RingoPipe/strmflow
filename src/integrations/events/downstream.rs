use super::collapse::{collapse_bulk_creates, prune_covered_ancestors};
use super::protected::build_protected_set;
use crate::models::DownstreamChangeEvent;
use crate::path_utils::{norm_slash_path, parent_slash_path};
use std::collections::{HashMap, HashSet};

pub(super) fn dedup_events(events: &[DownstreamChangeEvent]) -> Vec<DownstreamChangeEvent> {
    let mut deduped: Vec<DownstreamChangeEvent> = Vec::with_capacity(events.len());
    let mut idx_by_key: HashMap<(String, String), usize> = HashMap::new();
    for ev in events {
        let norm_lp = norm_slash_path(&ev.local_path);
        let key = (ev.action.clone(), norm_lp.clone());
        if let Some(&idx) = idx_by_key.get(&key) {
            if ev.is_dir {
                deduped[idx].is_dir = true;
                deduped[idx].media_kind = "folder".to_string();
            }
            if deduped[idx].cloud_rel_path.is_empty() && !ev.cloud_rel_path.is_empty() {
                deduped[idx].cloud_rel_path = ev.cloud_rel_path.clone();
            }
            continue;
        }
        let mut cloned = ev.clone();
        cloned.local_path = norm_lp;
        if !cloned.cloud_rel_path.is_empty() {
            cloned.cloud_rel_path = norm_slash_path(&cloned.cloud_rel_path);
        }
        idx_by_key.insert(key, deduped.len());
        deduped.push(cloned);
    }
    deduped
}

pub(super) fn suppress_sibling_metadata(
    creates: &mut Vec<DownstreamChangeEvent>,
    others: &[DownstreamChangeEvent],
) {
    let mut active_media_dirs: HashSet<String> = HashSet::new();
    for ev in creates.iter().chain(others.iter()) {
        if ev.media_kind == "folder" || ev.is_dir {
            active_media_dirs.insert(ev.local_path.clone());
        } else if ev.media_kind == "strm" {
            active_media_dirs.insert(parent_slash_path(&ev.local_path));
        }
    }
    if !active_media_dirs.is_empty() {
        creates.retain(|ev| {
            if ev.media_kind != "metadata" || ev.is_dir {
                return true;
            }
            let p = parent_slash_path(&ev.local_path);
            !active_media_dirs.contains(&p)
        });
    }
}

pub fn optimize_downstream_events(
    events: &[DownstreamChangeEvent],
    protected_roots: &[String],
) -> Vec<DownstreamChangeEvent> {
    let protected_set = build_protected_set(protected_roots);

    // Exact dedup by (action, norm_local_path)
    let deduped = dedup_events(events);

    // Partition deletes first, then creates, then upgrades/others
    let mut deletes = Vec::new();
    let mut creates = Vec::new();
    let mut others = Vec::new();
    for ev in deduped {
        match ev.action.as_str() {
            "delete" => deletes.push(ev),
            "create" => creates.push(ev),
            _ => others.push(ev),
        }
    }

    // Prune child events already covered by an ancestor folder event
    deletes = prune_covered_ancestors(deletes);
    creates = prune_covered_ancestors(creates);

    // Suppress redundant sibling metadata (.jpg/.nfo) creates when same parent already has strm/folder activity
    suppress_sibling_metadata(&mut creates, &others);

    // Collapse >= 3 file creates in the same non-protected parent dir into 1 folder create
    // (never collapse individual file deletes into a parent folder delete).
    creates = collapse_bulk_creates(creates, &protected_set);

    let mut out = Vec::with_capacity(deletes.len() + creates.len() + others.len());
    out.extend(deletes);
    out.extend(creates);
    out.extend(others);
    out
}
