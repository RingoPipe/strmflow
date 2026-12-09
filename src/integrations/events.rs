use crate::models::DownstreamChangeEvent;
use std::collections::{HashMap, HashSet};

const BULK_CREATE_COLLAPSE_THRESHOLD: usize = 3;

pub fn norm_slash_path(p: &str) -> String {
    let raw = p.trim().replace('\\', "/");
    if raw.is_empty() {
        return String::new();
    }
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn parent_slash_path(p: &str) -> String {
    let norm = norm_slash_path(p);
    if norm.is_empty() || norm == "/" {
        return "/".to_string();
    }
    match norm.rfind('/') {
        Some(0) => "/".to_string(),
        Some(idx) => norm[..idx].to_string(),
        None => String::new(),
    }
}

pub fn is_strict_descendant_path(child: &str, ancestor: &str) -> bool {
    let c = norm_slash_path(child);
    let a = norm_slash_path(ancestor);
    if c.is_empty() || a.is_empty() || c == a {
        return false;
    }
    if a == "/" {
        return c.starts_with('/') && c.len() > 1;
    }
    c.starts_with(&format!("{}/", a))
}

fn build_protected_set(protected_roots: &[String]) -> HashSet<String> {
    let mut protected_set: HashSet<String> = HashSet::new();
    protected_set.insert(String::new());
    protected_set.insert("/".to_string());
    for r in protected_roots {
        let n = norm_slash_path(r);
        if !n.is_empty() {
            protected_set.insert(n);
        }
    }
    protected_set
}

fn dedup_events(events: &[DownstreamChangeEvent]) -> Vec<DownstreamChangeEvent> {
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

fn prune_covered_ancestors(list: Vec<DownstreamChangeEvent>) -> Vec<DownstreamChangeEvent> {
    let dir_ancestors: Vec<String> = list
        .iter()
        .filter(|e| e.is_dir && !e.local_path.is_empty())
        .map(|e| e.local_path.clone())
        .collect();
    if dir_ancestors.is_empty() {
        return list;
    }
    list.into_iter()
        .filter(|e| {
            !dir_ancestors
                .iter()
                .any(|anc| is_strict_descendant_path(&e.local_path, anc))
        })
        .collect()
}

fn suppress_sibling_metadata(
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

fn collapse_bulk_creates(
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

pub fn optimize_downstream_events(
    events: &[DownstreamChangeEvent],
    protected_roots: &[String],
) -> Vec<DownstreamChangeEvent> {
    let protected_set = build_protected_set(protected_roots);

    // Step 1: exact dedup by (action, norm_local_path)
    let deduped = dedup_events(events);

    // Step 2: partition deletes first, then creates, then upgrades/others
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

    // Step 3: prune child events already covered by an ancestor folder event
    deletes = prune_covered_ancestors(deletes);
    creates = prune_covered_ancestors(creates);

    // Step 4: suppress redundant sibling metadata (.jpg/.nfo) creates when same parent already has strm/folder activity
    suppress_sibling_metadata(&mut creates, &others);

    // Step 5: collapse >= 3 file creates in the same non-protected parent dir into 1 folder create
    // (NEVER collapse individual file deletes into a parent folder delete!)
    creates = collapse_bulk_creates(creates, &protected_set);

    let mut out = Vec::with_capacity(deletes.len() + creates.len() + others.len());
    out.extend(deletes);
    out.extend(creates);
    out.extend(others);
    out
}

pub fn optimize_deep_refresh_paths(
    paths: &HashSet<String>,
    protected_roots: &[String],
) -> Vec<String> {
    let protected_set = build_protected_set(protected_roots);

    let mut norm_paths: Vec<String> = paths
        .iter()
        .map(|p| norm_slash_path(p))
        .filter(|p| !p.is_empty())
        .collect();
    norm_paths.sort();
    norm_paths.dedup();

    let mut parent_counts: HashMap<String, usize> = HashMap::new();
    for p in &norm_paths {
        let parent = parent_slash_path(p);
        if !protected_set.contains(&parent) {
            *parent_counts.entry(parent).or_insert(0) += 1;
        }
    }

    let mut collapsed: Vec<String> = Vec::new();
    for p in norm_paths {
        let parent = parent_slash_path(&p);
        if parent_counts.get(&parent).copied().unwrap_or(0) >= BULK_CREATE_COLLAPSE_THRESHOLD {
            collapsed.push(parent);
        } else {
            collapsed.push(p);
        }
    }
    collapsed.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
    collapsed.dedup();

    let mut kept: Vec<String> = Vec::new();
    for cand in collapsed {
        if !kept.iter().any(|anc| is_strict_descendant_path(&cand, anc)) {
            kept.push(cand);
        }
    }
    kept
}
