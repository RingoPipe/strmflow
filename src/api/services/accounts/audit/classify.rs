use crate::models::GoogleAccount;

fn sanitize_audit_error_snippet(err_msg: &str) -> String {
    let mut out = String::with_capacity(err_msg.len().min(200));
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

    let mut tokens_redacted = String::with_capacity(out.len());
    let mut prev_was_bearer = false;
    for (idx, part) in out.split_whitespace().enumerate() {
        if idx > 0 {
            tokens_redacted.push(' ');
        }
        if prev_was_bearer {
            tokens_redacted.push_str("[REDACTED]");
            prev_was_bearer = false;
            continue;
        }
        let lower = part.to_ascii_lowercase();
        if let Some((key, _val)) = part.split_once('=') {
            let key_low = key.to_ascii_lowercase();
            if key_low.contains("token")
                || key_low.contains("secret")
                || key_low.contains("password")
                || key_low.contains("private_key")
                || key_low.contains("assertion")
            {
                tokens_redacted.push_str(key);
                tokens_redacted.push_str("=[REDACTED]");
                continue;
            }
        }
        if lower == "bearer" {
            tokens_redacted.push_str(part);
            prev_was_bearer = true;
            continue;
        }
        tokens_redacted.push_str(part);
    }

    tokens_redacted.chars().take(180).collect()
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
