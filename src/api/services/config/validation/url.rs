pub(super) fn validate_http_url_optional(field: &str, raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(format!("{} 包含非法控制字符", field));
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|_| format!("{} 必须是有效的 http:// 或 https:// URL", field))?;
    match parsed.scheme() {
        "http" | "https" => {}
        scheme => {
            return Err(format!(
                "{} 使用了不支持的 URL 协议 '{}'（仅支持 http 和 https）",
                field, scheme
            ));
        }
    }
    if parsed
        .host_str()
        .map(|h| h.trim().is_empty())
        .unwrap_or(true)
    {
        return Err(format!("{} 必须包含有效的主机名", field));
    }
    Ok(())
}

pub(super) fn validate_proxy_url_optional(
    field: &str,
    raw: &str,
    policy: &crate::outbound::OutboundPolicy,
) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    policy
        .validate_proxy_url(trimmed)
        .map(|_| ())
        .map_err(|e| format!("{}: {}", field, e))
}

pub(in crate::api) fn validate_strm_base_url_optional(
    field: &str,
    raw: &str,
) -> Result<(), String> {
    if raw.trim().is_empty() {
        return Ok(());
    }
    if raw.contains('\0') || raw.chars().any(|c| c.is_control()) {
        return Err(format!("{} 包含非法控制字符", field));
    }
    Ok(())
}

pub(super) fn validate_oauth_redirect_uri_optional(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    validate_http_url_optional("server.oauth_redirect_uri", trimmed)?;
    let parsed = url::Url::parse(trimmed)
        .map_err(|_| "server.oauth_redirect_uri 必须是有效的 http(s) URL".to_string())?;
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("server.oauth_redirect_uri 不能包含 '?' 或 '#'".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_http_url_optional_checks_scheme_host_and_control_chars() {
        assert!(validate_http_url_optional("u", "").is_ok());
        assert!(validate_http_url_optional("u", "   ").is_ok());
        assert!(validate_http_url_optional("u", "https://example.com:8443/path").is_ok());
        assert!(validate_http_url_optional("u", "http://127.0.0.1:8096").is_ok());

        assert!(validate_http_url_optional("u", "https://example.com\n").is_ok()); // trimmed
        assert!(validate_http_url_optional("u", "https://exa\x07mple.com").is_err());
        assert!(validate_http_url_optional("u", "not a url").is_err());
        assert!(validate_http_url_optional("u", "ftp://example.com/file").is_err());
        assert!(validate_http_url_optional("u", "javascript:alert(1)").is_err());
    }

    #[test]
    fn validate_strm_base_url_optional_rejects_control_chars_and_allows_empty() {
        assert!(validate_strm_base_url_optional("base", "").is_ok());
        assert!(validate_strm_base_url_optional("base", "   ").is_ok());
        assert!(validate_strm_base_url_optional("base", "https://cdn.example.com/d").is_ok());
        assert!(validate_strm_base_url_optional("base", "/mnt/media").is_ok());
        assert!(validate_strm_base_url_optional("base", "https://a.com/\0bad").is_err());
        assert!(validate_strm_base_url_optional("base", "https://a.com/\r\n").is_err());
    }

    #[test]
    fn validate_oauth_redirect_uri_optional_rejects_query_and_fragment() {
        assert!(validate_oauth_redirect_uri_optional("").is_ok());
        assert!(
            validate_oauth_redirect_uri_optional("https://app.example.com/oauth/callback").is_ok()
        );
        assert!(validate_oauth_redirect_uri_optional("https://app.example.com/cb?foo=1").is_err());
        assert!(validate_oauth_redirect_uri_optional("https://app.example.com/cb#frag").is_err());
        assert!(validate_oauth_redirect_uri_optional("ftp://app.example.com/cb").is_err());
    }
}
