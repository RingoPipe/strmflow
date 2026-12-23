use super::protected::build_protected_set;
use super::BULK_CREATE_COLLAPSE_THRESHOLD;
use crate::path_utils::{norm_slash_path, parent_slash_path, AncestorPrefixSet};
use std::collections::{HashMap, HashSet};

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
    let mut kept_ancestors = AncestorPrefixSet::new();
    for cand in collapsed {
        if !kept_ancestors.has_strict_ancestor(&cand) {
            kept_ancestors.insert(&cand);
            kept.push(cand);
        }
    }
    kept
}
