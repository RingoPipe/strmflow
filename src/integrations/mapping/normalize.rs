/// Normalizes a prefix rule path to forward slashes and strips trailing slashes
/// while preserving POSIX root `/` and Windows drive roots such as `C:/`.
pub(super) fn normalize_prefix(raw: &str) -> String {
    crate::path_utils::norm_slash_path(raw)
}

pub(super) fn join_prefix_and_rel(to: &str, rel: &str) -> String {
    let rel_clean = rel.trim_start_matches('/');
    if rel_clean.is_empty() {
        if to.is_empty() {
            return "/".to_string();
        }
        return to.to_string();
    }
    if to.is_empty() {
        format!("/{}", rel_clean)
    } else if to.ends_with('/') {
        format!("{}{}", to, rel_clean)
    } else {
        format!("{}/{}", to, rel_clean)
    }
}

/// Applies a single normalized prefix rule on a forward-slash path with strict segment boundaries.
pub(super) fn apply_normalized_prefix_rule(
    norm_path: &str,
    from: &str,
    to: &str,
) -> Option<String> {
    if from.is_empty() {
        return None;
    }
    if from == "/" {
        let rest = norm_path.strip_prefix('/')?;
        return Some(join_prefix_and_rel(to, rest));
    }
    if from.ends_with('/') {
        let rest = norm_path.strip_prefix(from)?;
        return Some(join_prefix_and_rel(to, rest));
    }
    if norm_path == from {
        return Some(to.to_string());
    }
    let rest = norm_path
        .strip_prefix(from)
        .and_then(|r| r.strip_prefix('/'))?;
    if rest.is_empty() {
        if to.is_empty() {
            return Some("/".to_string());
        }
        if to.ends_with('/') {
            return Some(to.to_string());
        }
        return Some(format!("{}/", to));
    }
    Some(join_prefix_and_rel(to, rest))
}

pub(in crate::integrations) fn parent_dir_str(path_or_dir: &str) -> String {
    crate::path_utils::posix_parent_dir(path_or_dir)
}
