use crate::models::GoogleAccount;

fn is_sensitive_key(key: &str) -> bool {
    let key_low = key.to_ascii_lowercase();
    key_low.contains("token")
        || key_low.contains("secret")
        || key_low.contains("password")
        || key_low.contains("passwd")
        || key_low.contains("private_key")
        || key_low.contains("api_key")
        || key_low.contains("apikey")
        || key_low.contains("credential")
        || key_low.contains("assertion")
        || key_low.contains("authorization")
}

fn scan_json_string_end(bytes: &[u8], open_quote: usize) -> Option<usize> {
    let mut i = open_quote + 1;
    let mut escaped = false;
    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
        } else if b == b'\\' {
            escaped = true;
        } else if b == b'"' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn redact_json_sensitive_values(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'"' {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let Some(key_end) = scan_json_string_end(bytes, i) else {
            out.push_str(&input[i..]);
            break;
        };
        let key_inner = &input[i + 1..key_end];
        let mut j = key_end + 1;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j < bytes.len() && bytes[j] == b':' {
            j += 1;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'"' && is_sensitive_key(key_inner) {
                out.push_str(&input[i..j]);
                out.push_str("\"[REDACTED]\"");
                if let Some(val_end) = scan_json_string_end(bytes, j) {
                    i = val_end + 1;
                    continue;
                }
                break;
            }
        }
        out.push_str(&input[i..=key_end]);
        i = key_end + 1;
    }
    out
}

fn token_ends_with_auth_scheme(part: &str) -> bool {
    let trimmed = part.trim_matches(|c: char| {
        matches!(
            c,
            '"' | '\'' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | ':'
        )
    });
    if trimmed.eq_ignore_ascii_case("bearer") || trimmed.eq_ignore_ascii_case("basic") {
        return true;
    }
    for delim in [':', '='] {
        if let Some((_, tail)) = trimmed.rsplit_once(delim) {
            let tail_trimmed = tail.trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | '['));
            if tail_trimmed.eq_ignore_ascii_case("bearer")
                || tail_trimmed.eq_ignore_ascii_case("basic")
            {
                return true;
            }
        }
    }
    false
}

fn redact_url_userinfo(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(scheme_pos) = rest.find("://") {
        let authority_start = scheme_pos + 3;
        let after_scheme = &rest[authority_start..];
        let authority_end = after_scheme
            .find(|c: char| {
                c.is_whitespace() || matches!(c, '/' | '?' | '#' | '"' | '\'' | ')' | ']' | '}')
            })
            .unwrap_or(after_scheme.len());
        let authority = &after_scheme[..authority_end];
        if let Some(at_pos) = authority.rfind('@') {
            out.push_str(&rest[..authority_start]);
            out.push_str("[REDACTED]@");
            out.push_str(&authority[at_pos + 1..]);
        } else {
            out.push_str(&rest[..authority_start + authority_end]);
        }
        rest = &rest[authority_start + authority_end..];
    }
    out.push_str(rest);
    out
}

fn redact_query_or_form_token(part: &str) -> String {
    let mut redacted = String::with_capacity(part.len());
    for (seg_idx, seg) in part.split('&').enumerate() {
        if seg_idx > 0 {
            redacted.push('&');
        }
        if let Some((raw_key, _val)) = seg.split_once('=') {
            if let Some((prefix, qkey)) = raw_key.rsplit_once('?') {
                if is_sensitive_key(qkey) {
                    redacted.push_str(prefix);
                    redacted.push('?');
                    redacted.push_str(qkey);
                    redacted.push_str("=[REDACTED]");
                    continue;
                }
            } else if is_sensitive_key(raw_key) {
                redacted.push_str(raw_key);
                redacted.push_str("=[REDACTED]");
                continue;
            }
        }
        redacted.push_str(seg);
    }
    redacted
}

pub(in crate::api) fn sanitize_upstream_error_with_limit(
    err_msg: &str,
    max_chars: usize,
) -> String {
    let mut out = String::with_capacity(err_msg.len().min(max_chars.saturating_add(32)));
    let mut rest = err_msg;
    while !rest.is_empty() {
        if let Some(idx) = rest.find("-----BEGIN ") {
            out.push_str(&rest[..idx]);
            out.push_str("[REDACTED_PEM]");
            if let Some(end_idx) = rest[idx..].find("-----END ") {
                let after_end = &rest[idx + end_idx..];
                if let Some(tail_idx) = after_end.find("-----") {
                    let after_marker = &after_end[tail_idx + 5..];
                    if let Some(close_idx) = after_marker.find("-----") {
                        rest = &after_marker[close_idx + 5..];
                        continue;
                    }
                }
            }
            break;
        }
        out.push_str(rest);
        break;
    }

    let url_redacted = redact_url_userinfo(&out);
    let json_redacted = redact_json_sensitive_values(&url_redacted);

    let mut tokens_redacted = String::with_capacity(json_redacted.len());
    let mut prev_was_auth_scheme = false;
    for (idx, part) in json_redacted.split_whitespace().enumerate() {
        if idx > 0 {
            tokens_redacted.push(' ');
        }
        if prev_was_auth_scheme {
            tokens_redacted.push_str("[REDACTED]");
            prev_was_auth_scheme = false;
            continue;
        }
        let ends_with_auth = token_ends_with_auth_scheme(part);
        if part.contains('=') {
            tokens_redacted.push_str(&redact_query_or_form_token(part));
            if ends_with_auth {
                prev_was_auth_scheme = true;
            }
            continue;
        }
        if ends_with_auth {
            tokens_redacted.push_str(part);
            prev_was_auth_scheme = true;
            continue;
        }
        tokens_redacted.push_str(part);
    }

    tokens_redacted.chars().take(max_chars).collect()
}

pub(in crate::api) fn sanitize_upstream_error_snippet(err_msg: &str) -> String {
    sanitize_upstream_error_with_limit(err_msg, 400)
}

pub(super) fn sanitize_audit_error_snippet(err_msg: &str) -> String {
    sanitize_upstream_error_with_limit(err_msg, 180)
}

pub(in crate::api) fn classify_audit_token_error(
    is_sa: bool,
    err_msg: &str,
) -> (&'static str, String) {
    let low = err_msg.to_ascii_lowercase();
    let is_permanent = low.contains("invalid_grant")
        || low.contains("account not found")
        || low.contains("invalid jwt signature")
        || low.contains("invalid_client")
        || low.contains("deleted_client")
        || low.contains("unauthorized_client")
        || low.contains("token has been expired or revoked")
        || low.contains("pkcs8")
        || low.contains("private_key")
        || low.contains("缺少 client_email")
        || low.contains("缺少 refresh_token")
        || low.contains("http 400")
        || low.contains("http 401")
        || low.contains("status 400")
        || low.contains("status 401")
        || low.contains("(400)")
        || low.contains("(401)")
        || low.contains("400 bad request")
        || low.contains("401 unauthorized");

    let snippet = sanitize_audit_error_snippet(err_msg);
    if is_permanent {
        let prefix = if is_sa {
            "SA 凭证永久失效（云端 SA 可能已被删除或私钥吊销）"
        } else {
            "OAuth 凭证永久失效（令牌已过期、被撤销或客户端无效）"
        };
        ("dead", format!("{}：{}", prefix, snippet))
    } else {
        (
            "transient_error",
            format!("临时网络或限流波动（建议稍后复测，请勿误删）：{}", snippet),
        )
    }
}

pub(super) fn account_is_drive_scoped(acc: &GoogleAccount) -> bool {
    if acc.is_service_account() {
        return true;
    }
    let scopes = acc.oauth_scopes.trim().to_ascii_lowercase();
    scopes.is_empty() || scopes.contains("/auth/drive")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::GoogleAuthType;
    use chrono::Utc;

    fn sample_account(auth_type: GoogleAuthType, oauth_scopes: &str) -> GoogleAccount {
        GoogleAccount {
            id: "acc-1".into(),
            name: "Account".into(),
            email: "user@example.com".into(),
            auth_type,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: oauth_scopes.into(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn classify_audit_token_error_covers_permanent_signatures_and_prefixes() {
        let permanent_cases = [
            "Account not found",
            "INVALID_CLIENT",
            "deleted_client",
            "unauthorized_client",
            "bad pkcs8 pem",
            "missing private_key field",
            "缺少 client_email",
            "缺少 refresh_token",
            "HTTP 401 Unauthorized",
            "status 400 error",
            "status 401 error",
            "upstream failed (400)",
            "upstream failed (401)",
            "400 Bad Request",
            "401 Unauthorized",
        ];
        for msg in permanent_cases {
            let (st_sa, reason_sa) = classify_audit_token_error(true, msg);
            assert_eq!(st_sa, "dead", "expected dead for SA msg: {}", msg);
            assert!(reason_sa.starts_with("SA 凭证永久失效"));

            let (st_oauth, reason_oauth) = classify_audit_token_error(false, msg);
            assert_eq!(st_oauth, "dead", "expected dead for OAuth msg: {}", msg);
            assert!(reason_oauth.starts_with("OAuth 凭证永久失效"));
        }
    }

    #[test]
    fn classify_audit_token_error_truncates_multibyte_snippet_safely() {
        let long_msg = "错".repeat(250);
        let (status, reason) = classify_audit_token_error(false, &long_msg);
        assert_eq!(status, "transient_error");
        let expected_snippet = "错".repeat(180);
        assert!(reason.ends_with(&expected_snippet));
        assert!(!reason.ends_with(&"错".repeat(181)));
    }

    #[test]
    fn classify_audit_token_error_redacts_sensitive_tokens_and_pem_material() {
        let (st1, reason1) = classify_audit_token_error(
            false,
            "HTTP 401 Unauthorized: Bearer ya29.super-secret-tok refresh_token=1//0secret client_secret=csec-123",
        );
        assert_eq!(st1, "dead");
        assert!(!reason1.contains("ya29.super-secret-tok"));
        assert!(!reason1.contains("1//0secret"));
        assert!(!reason1.contains("csec-123"));
        assert!(reason1.contains("[REDACTED]"));

        let (st2, reason2) = classify_audit_token_error(
            true,
            "pkcs8 parse failed: -----BEGIN PRIVATE KEY-----MIIEvgIBADAN-----END PRIVATE KEY-----",
        );
        assert_eq!(st2, "dead");
        assert!(!reason2.contains("MIIEvgIBADAN"));
        assert!(reason2.contains("[REDACTED_PEM]"));
    }

    #[test]
    fn sanitize_audit_error_snippet_redacts_chained_params_json_and_quoted_bearer() {
        let chained = sanitize_audit_error_snippet(
            "POST failed: grant_type=refresh_token&client_secret=csec-123&refresh_token=1//0secret",
        );
        assert!(!chained.contains("csec-123"));
        assert!(!chained.contains("1//0secret"));
        assert!(chained.contains("grant_type=refresh_token"));
        assert!(chained.contains("client_secret=[REDACTED]"));
        assert!(chained.contains("refresh_token=[REDACTED]"));

        let assertion = sanitize_audit_error_snippet(
            "grant_type=urn:ietf:params:oauth:grant-type:jwt-bearer&assertion=eyJ.secret.sig failed",
        );
        assert!(!assertion.contains("eyJ.secret.sig"));
        assert!(assertion.contains("assertion=[REDACTED]"));
        assert!(assertion.contains("failed"));

        let url_q = sanitize_audit_error_snippet(
            "GET https://example.com/auth?foo=1&refresh_token=1//0secret&bar=2 and https://example.com/t?access_token=ya29.qsec&ok=1",
        );
        assert!(!url_q.contains("1//0secret"));
        assert!(!url_q.contains("ya29.qsec"));
        assert!(url_q.contains("foo=1&refresh_token=[REDACTED]&bar=2"));
        assert!(url_q.contains("access_token=[REDACTED]&ok=1"));

        let json_body = sanitize_audit_error_snippet(
            r#"{"error":"invalid_grant","access_token":"ya29.json-tok","refresh_token": "1//0json-rt","private_key":"pk-secret"}"#,
        );
        assert!(!json_body.contains("ya29.json-tok"));
        assert!(!json_body.contains("1//0json-rt"));
        assert!(!json_body.contains("pk-secret"));
        assert!(json_body.contains(r#""error":"invalid_grant""#));
        assert!(json_body.contains(r#""access_token":"[REDACTED]""#));
        assert!(json_body.contains(r#""refresh_token": "[REDACTED]""#));
        assert!(json_body.contains(r#""private_key":"[REDACTED]""#));

        let quoted_hdr = sanitize_audit_error_snippet(
            r#"headers={"Authorization":"Bearer ya29.hdr1"} raw="Bearer ya29.hdr2" single='Bearer ya29.hdr3'"#,
        );
        assert!(!quoted_hdr.contains("ya29.hdr1"));
        assert!(!quoted_hdr.contains("ya29.hdr2"));
        assert!(!quoted_hdr.contains("ya29.hdr3"));
        assert!(quoted_hdr.contains("[REDACTED]"));

        let proxy_and_basic = sanitize_upstream_error_snippet(
            "proxy https://alice:s3cr3t@proxy.example.com:8080/v1 failed; Authorization: Basic dXNlcjpwYXNz api_key=key-999 passwd=pw-1",
        );
        assert!(!proxy_and_basic.contains("alice:s3cr3t"));
        assert!(!proxy_and_basic.contains("dXNlcjpwYXNz"));
        assert!(!proxy_and_basic.contains("key-999"));
        assert!(!proxy_and_basic.contains("pw-1"));
        assert!(proxy_and_basic.contains("https://[REDACTED]@proxy.example.com:8080/v1"));
        assert!(proxy_and_basic.contains("Basic [REDACTED]"));
        assert!(proxy_and_basic.contains("api_key=[REDACTED]"));
        assert!(proxy_and_basic.contains("passwd=[REDACTED]"));
    }

    #[test]
    fn account_is_drive_scoped_distinguishes_sa_empty_drive_and_other_scopes() {
        let sa = sample_account(
            GoogleAuthType::ServiceAccount,
            "https://www.googleapis.com/auth/cloud-platform",
        );
        assert!(account_is_drive_scoped(&sa));

        let oauth_empty = sample_account(GoogleAuthType::OAuth, "   ");
        assert!(account_is_drive_scoped(&oauth_empty));

        let oauth_drive = sample_account(
            GoogleAuthType::OAuth,
            "openid https://www.googleapis.com/AUTH/DRIVE.readonly",
        );
        assert!(account_is_drive_scoped(&oauth_drive));

        let oauth_other = sample_account(
            GoogleAuthType::OAuth,
            "openid email https://www.googleapis.com/auth/userinfo.profile",
        );
        assert!(!account_is_drive_scoped(&oauth_other));
    }
}
