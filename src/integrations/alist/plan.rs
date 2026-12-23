use super::super::mapping::{parent_dir_str, CompiledPathMappings};
use crate::models::AlistTarget;
use std::collections::HashSet;

pub const MAX_ALIST_REFRESH_DIRS: usize = 40;

pub(in super::super) fn plan_alist_refreshes(
    target: &AlistTarget,
    cloud_full_paths: &[(String, bool)],
) -> Vec<String> {
    let has_mapping_rules = !target.regex_mappings.is_empty() || !target.mappings.is_empty();
    let compiled = CompiledPathMappings::compile(&target.regex_mappings, &target.mappings);
    let mut dirs = HashSet::new();
    for (cp, is_dir) in cloud_full_paths {
        let (mapped, matched) = compiled.apply(cp, &[]);
        if has_mapping_rules && !matched {
            continue;
        }
        let mut parent = parent_dir_str(&mapped);
        if !parent.starts_with('/') {
            parent = format!("/{}", parent);
        }
        dirs.insert(parent);
        if *is_dir {
            let mut self_dir = mapped.trim_end_matches('/').to_string();
            if !self_dir.starts_with('/') {
                self_dir = format!("/{}", self_dir);
            }
            if self_dir != "/" {
                dirs.insert(self_dir);
            }
        }
    }
    let mut out: Vec<String> = dirs.into_iter().collect();
    out.sort_by(|a, b| {
        a.matches('/')
            .count()
            .cmp(&b.matches('/').count())
            .then_with(|| a.cmp(b))
    });
    if out.len() > MAX_ALIST_REFRESH_DIRS {
        out.truncate(MAX_ALIST_REFRESH_DIRS);
    }
    out.sort();
    out
}
