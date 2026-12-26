use crate::path_utils::norm_slash_path;
use std::collections::HashSet;

pub(super) fn build_protected_set(protected_roots: &[String]) -> HashSet<String> {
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
