use super::super::mapping::{
    compile_regex_rules, parent_dir_str, CompiledPathMappings, CompiledRegexRule,
};
use crate::models::{RcloneTarget, RegexMappingRule};
use crate::path_utils::AncestorPrefixSet;
use std::collections::{HashMap, HashSet};

pub const MAX_RCLONE_REFRESH_DIRS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RcloneRefreshHint {
    pub path: String,
    pub is_dir: bool,
    pub is_deleted: bool,
}

pub(in super::super) fn plan_rclone_refreshes(
    shared_regex: &[RegexMappingRule],
    target: &RcloneTarget,
    hints: &[RcloneRefreshHint],
) -> Vec<(String, bool)> {
    let compiled_shared = compile_regex_rules(shared_regex);
    plan_rclone_refreshes_with_compiled(&compiled_shared, !shared_regex.is_empty(), target, hints)
}

pub(super) fn plan_rclone_refreshes_with_compiled(
    shared_regex: &[CompiledRegexRule],
    has_shared_regex: bool,
    target: &RcloneTarget,
    hints: &[RcloneRefreshHint],
) -> Vec<(String, bool)> {
    let has_mapping_rules =
        has_shared_regex || !target.regex_mappings.is_empty() || !target.mappings.is_empty();
    let compiled_target = CompiledPathMappings::compile(&target.regex_mappings, &target.mappings);
    let mut by_dir: HashMap<String, bool> = HashMap::new();
    for h in hints {
        let (mapped, matched) = compiled_target.apply(&h.path, shared_regex);
        // Multi-drive safety: when mapping rules are configured on this Rclone target/shared set,
        // skip paths that did not match any mapping rule so foreign-drive paths are never refreshed.
        if has_mapping_rules && !matched {
            continue;
        }
        let parent = parent_dir_str(&mapped).trim_matches('/').to_string();
        // Refresh parent directory non-recursively so large library roots never trigger full recursive walks
        by_dir.entry(parent).or_insert(false);

        // For alive/moved-in directories, recursively refresh only nested show/season subtrees
        // (depth >= 2, i.e., contains '/'). Shallow top-level library roots (e.g. "Anime", "Movie")
        // stay non-recursive to prevent accidental whole-library VFS scans.
        if h.is_dir && !h.is_deleted {
            let self_dir = mapped.trim_matches('/').to_string();
            if !self_dir.is_empty() {
                if self_dir.contains('/') {
                    by_dir.insert(self_dir, true);
                } else {
                    by_dir.entry(self_dir).or_insert(false);
                }
            }
        }
    }

    let mut recursive_dirs: Vec<String> = by_dir
        .iter()
        .filter(|&(_, &rec)| rec)
        .map(|(d, _)| d.clone())
        .collect();
    recursive_dirs.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));

    let mut kept_recursive: Vec<String> = Vec::new();
    let mut kept_recursive_ancestors = AncestorPrefixSet::new_relative_root();
    for d in recursive_dirs {
        if !kept_recursive_ancestors.has_strict_ancestor(&d) {
            kept_recursive_ancestors.insert(&d);
            kept_recursive.push(d);
        }
    }

    let mut non_rec: Vec<String> = by_dir
        .into_iter()
        .filter_map(|(d, rec)| (!rec).then_some(d))
        .filter(|d| !kept_recursive_ancestors.has_ancestor_or_self(d))
        .collect();

    // If a massive cross-directory storm produces too many non-recursive directories,
    // fold >= 3 sibling directories under the same non-empty parent into that parent.
    if kept_recursive.len() + non_rec.len() > MAX_RCLONE_REFRESH_DIRS {
        let mut by_parent: HashMap<String, Vec<String>> = HashMap::new();
        for d in non_rec {
            let p = parent_dir_str(&d).trim_matches('/').to_string();
            by_parent.entry(p).or_default().push(d);
        }
        let mut folded = HashSet::new();
        for (p, children) in by_parent {
            if !p.is_empty() && children.len() >= 3 {
                folded.insert(p);
            } else {
                for c in children {
                    folded.insert(c);
                }
            }
        }
        non_rec = folded.into_iter().collect();
    }

    let mut out: Vec<(String, bool)> = kept_recursive.iter().map(|d| (d.clone(), true)).collect();
    non_rec.sort();
    for d in non_rec {
        out.push((d, false));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));

    // Hard cap to prevent unbounded Rclone RC flooding while holding drive_lock
    if out.len() > MAX_RCLONE_REFRESH_DIRS {
        out.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| a.0.matches('/').count().cmp(&b.0.matches('/').count()))
                .then_with(|| a.0.cmp(&b.0))
        });
        out.truncate(MAX_RCLONE_REFRESH_DIRS);
        out.sort_by(|a, b| a.0.cmp(&b.0));
    }
    out
}
