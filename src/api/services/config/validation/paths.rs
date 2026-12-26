use std::path::Path;

pub(in crate::api) fn validate_safe_path_no_traversal(
    field: &str,
    raw: &str,
    allow_empty: bool,
) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        if allow_empty {
            return Ok(());
        }
        return Err(format!("{} 不能为空", field));
    }
    if trimmed.contains('\0') || trimmed.chars().any(|c| c.is_control()) {
        return Err(format!("{} 包含非法控制字符", field));
    }
    let normalized = trimmed.replace('\\', "/");
    for comp in Path::new(&normalized).components() {
        if matches!(comp, std::path::Component::ParentDir) {
            return Err(format!("{} 不能包含 '..' 路径遍历", field));
        }
    }
    Ok(())
}

pub(super) fn validate_gd_webhook_path(raw: &str) -> Result<(), String> {
    if !raw.starts_with('/') {
        return Err("server.gd_webhook_path 必须以 '/' 开头".to_string());
    }
    if raw.contains('\0') || raw.chars().any(|c| c.is_control()) {
        return Err("server.gd_webhook_path 包含非法控制字符".to_string());
    }
    if raw.chars().any(|c| c.is_whitespace()) {
        return Err("server.gd_webhook_path 不能包含空白字符".to_string());
    }
    if raw.contains('?') || raw.contains('#') {
        return Err("server.gd_webhook_path 不能包含 '?' 或 '#'".to_string());
    }
    if raw.contains('\\') {
        return Err("server.gd_webhook_path 不能包含反斜杠".to_string());
    }
    if raw.contains('%') {
        return Err("server.gd_webhook_path 不能包含百分号编码序列".to_string());
    }
    let rest = &raw[1..];
    if rest.is_empty() {
        return Err("server.gd_webhook_path 必须至少包含一个路径段".to_string());
    }
    let mut first_seg = None;
    for seg in rest.split('/') {
        if seg.is_empty() {
            return Err("server.gd_webhook_path 不能包含空路径段".to_string());
        }
        if seg == "." || seg == ".." {
            return Err("server.gd_webhook_path 不能包含 '.' 或 '..' 路径段".to_string());
        }
        if first_seg.is_none() {
            first_seg = Some(seg);
        }
    }
    const RESERVED_PREFIXES: &[&str] =
        &["api", "healthz", "readyz", "metrics", "oauth", "webhooks"];
    if let Some(first) = first_seg {
        if RESERVED_PREFIXES
            .iter()
            .any(|prefix| first.eq_ignore_ascii_case(prefix))
        {
            return Err(format!(
                "server.gd_webhook_path 不能使用保留前缀 '/{}'",
                first.to_ascii_lowercase()
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_safe_path_no_traversal_handles_empty_control_and_parent_dirs() {
        assert!(validate_safe_path_no_traversal("p", "", true).is_ok());
        assert!(validate_safe_path_no_traversal("p", "  ", false).is_err());
        assert!(validate_safe_path_no_traversal("p", "/data/strm", false).is_ok());
        assert!(validate_safe_path_no_traversal("p", "/data/foo..bar/strm", false).is_ok());
        assert!(validate_safe_path_no_traversal("p", "/data/../etc", false).is_err());
        assert!(validate_safe_path_no_traversal("p", r"C:\data\..\secret", false).is_err());
        assert!(validate_safe_path_no_traversal("p", "/data/\0bad", false).is_err());
        assert!(validate_safe_path_no_traversal("p", "/data/\x1b[31m", false).is_err());
    }

    #[test]
    fn validate_gd_webhook_path_rejects_malformed_and_reserved_prefixes() {
        assert!(validate_gd_webhook_path("/gd-hook").is_ok());
        assert!(validate_gd_webhook_path("/custom/v1/notify").is_ok());

        for bad in [
            "gd-hook",
            "/",
            "/a//b",
            "/a/",
            "/./hook",
            "/a/../b",
            "/hook with space",
            "/hook?a=1",
            "/hook#frag",
            r"/hook\sub",
            "/hook%2f",
            "/hook\x00",
            "/api",
            "/API/v1",
            "/healthz",
            "/ReadyZ/check",
            "/metrics",
            "/oauth/callback",
            "/webhooks/gd",
        ] {
            assert!(
                validate_gd_webhook_path(bad).is_err(),
                "expected webhook path to be rejected: {:?}",
                bad
            );
        }
    }
}
