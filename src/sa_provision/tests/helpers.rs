use crate::models::DrivePermissionBrief;
use crate::sa_provision::helpers::{
    filter_safe_drive_revoke_permissions, is_retryable_sa_key_error,
    is_valid_group_email_for_revoke, normalize_drive_perm_role, sanitize_error_for_log,
};
use std::collections::HashSet;

#[test]
fn test_normalize_drive_perm_role_mappings_and_fallback() {
    assert_eq!(normalize_drive_perm_role("fileOrganizer"), "fileOrganizer");
    assert_eq!(
        normalize_drive_perm_role("  FILEORGANIZER "),
        "fileOrganizer"
    );
    assert_eq!(
        normalize_drive_perm_role("content_manager"),
        "fileOrganizer"
    );
    assert_eq!(normalize_drive_perm_role("writer"), "writer");
    assert_eq!(normalize_drive_perm_role("Contributor"), "writer");
    assert_eq!(normalize_drive_perm_role("commenter"), "commenter");
    assert_eq!(normalize_drive_perm_role("reader"), "reader");
    assert_eq!(normalize_drive_perm_role(""), "reader");
    assert_eq!(normalize_drive_perm_role("organizer"), "reader");
    assert_eq!(normalize_drive_perm_role("unknown_role"), "reader");
}

#[test]
fn test_is_retryable_sa_key_error_classification() {
    // Retryable: Google IAM eventual-consistency 404 & transient errors
    assert!(is_retryable_sa_key_error(
        "Google Cloud API hard error HTTP 404: {\"error\":{\"code\":404,\"message\":\"Service account sf-sa-02@demo-project.iam.gserviceaccount.com does not exist.\",\"status\":\"NOT_FOUND\"}}"
    ));
    assert!(is_retryable_sa_key_error(
        "Google Cloud API hard error HTTP 404: Unknown service account"
    ));
    assert!(is_retryable_sa_key_error(
        "Google Cloud API hard error HTTP 429: RESOURCE_EXHAUSTED"
    ));
    assert!(is_retryable_sa_key_error(
        "Google Cloud API hard error HTTP 503: Service Unavailable"
    ));
    assert!(is_retryable_sa_key_error(
        "error sending request: operation timed out"
    ));
    assert!(is_retryable_sa_key_error(
        "HTTP 409: ABORTED concurrent modification"
    ));
    assert!(is_retryable_sa_key_error(
        "HTTP 502 Bad Gateway connection reset by peer"
    ));

    // Non-retryable: hard 403/400/org-policy/API-disabled errors (even if SA name contains 404)
    assert!(!is_retryable_sa_key_error(
        "Google Cloud API hard error HTTP 403: PERMISSION_DENIED on sf-sa-404@demo.iam.gserviceaccount.com"
    ));
    assert!(!is_retryable_sa_key_error(
        "OAuth 客户端所属 GCP 项目尚未启用该 Google Cloud API，请先打开控制台启用后等待 1 分钟重试：https://console.developers.google.com/apis/api/iam.googleapis.com/overview?project=123"
    ));
    assert!(!is_retryable_sa_key_error(
        "Google Cloud API hard error HTTP 400: INVALID_ARGUMENT: Service account key creation is disabled by constraints/iam.disableServiceAccountKeyCreation"
    ));
    assert!(!is_retryable_sa_key_error(
        "Google Cloud API hard error HTTP 400: Maximum number of keys reached for sf-sa-404"
    ));
    assert!(!is_retryable_sa_key_error(
        "SERVICE_DISABLED: iam.googleapis.com is not enabled"
    ));
    assert!(!is_retryable_sa_key_error(
        "账号已开启只读保护，禁止创建私钥"
    ));
}

#[test]
fn test_is_valid_group_email_for_revoke_rejects_consumer_and_malformed() {
    assert!(is_valid_group_email_for_revoke("sa-pool@example.com"));
    assert!(is_valid_group_email_for_revoke("my-group@googlegroups.com"));
    assert!(is_valid_group_email_for_revoke(
        "  SA-Pool@Sub.Example.Org  "
    ));

    assert!(!is_valid_group_email_for_revoke(""));
    assert!(!is_valid_group_email_for_revoke("   "));
    assert!(!is_valid_group_email_for_revoke("not-an-email"));
    assert!(!is_valid_group_email_for_revoke("@example.com"));
    assert!(!is_valid_group_email_for_revoke("user@"));
    assert!(!is_valid_group_email_for_revoke("user@localhost"));
    assert!(!is_valid_group_email_for_revoke("bad email@example.com"));
    assert!(!is_valid_group_email_for_revoke("owner@gmail.com"));
    assert!(!is_valid_group_email_for_revoke("Owner@GMAIL.COM"));
    assert!(!is_valid_group_email_for_revoke("owner@googlemail.com"));
}

#[test]
fn test_filter_safe_drive_revoke_permissions_enforces_type_boundaries() {
    let mk_perm = |id: &str, perm_type: &str, email: &str| DrivePermissionBrief {
        id: id.into(),
        perm_type: perm_type.into(),
        role: "reader".into(),
        email_address: email.into(),
        display_name: String::new(),
    };

    let perms = vec![
        mk_perm("p_sa", "user", "SA1@demo.iam.gserviceaccount.com"),
        mk_perm("p_human_user", "user", "team@example.com"),
        mk_perm("p_group", "group", "team@example.com"),
        mk_perm("p_domain", "domain", "team@example.com"),
        mk_perm("p_anyone", "anyone", "team@example.com"),
        mk_perm("p_sa_as_group", "group", "sa1@demo.iam.gserviceaccount.com"),
        mk_perm("p_gmail_group", "group", "owner@gmail.com"),
    ];

    let mut sa_emails = HashSet::new();
    sa_emails.insert("sa1@demo.iam.gserviceaccount.com".to_string());

    let matched =
        filter_safe_drive_revoke_permissions(&perms, &sa_emails, Some("team@example.com"));
    let ids: Vec<&str> = matched.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, vec!["p_sa", "p_group"]);

    // Consumer @gmail.com must never match even if passed as group_email_lower.
    let gmail_matched =
        filter_safe_drive_revoke_permissions(&perms, &HashSet::new(), Some("owner@gmail.com"));
    assert!(gmail_matched.is_empty());
}

#[test]
fn test_sanitize_error_for_log_redacts_secrets_and_preserves_context() {
    let raw = "HTTP 500 Authorization: Bearer ya29.abc-123_XYZ \
               {\"private_key\":\"-----BEGIN PRIVATE KEY-----\\nSECRET_LINE\\n-----END PRIVATE KEY-----\",\
               \"privateKeyData\":\"YmFzZTY0c2VjcmV0\",\
               \"access_token\":\"at_secret\",\
               \"refresh_token\":\"rt_secret\",\
               \"client_secret\":\"cs_secret\",\
               \"id_token\":\"id_secret\"} \
               url=https://api.example.com?access_token=qtok&key=qkey&ok=1";

    let sanitized = sanitize_error_for_log(raw);
    for leaked in [
        "ya29.abc-123_XYZ",
        "SECRET_LINE",
        "YmFzZTY0c2VjcmV0",
        "at_secret",
        "rt_secret",
        "cs_secret",
        "id_secret",
        "qtok",
        "qkey",
    ] {
        assert!(
            !sanitized.contains(leaked),
            "expected '{}' to be redacted in: {}",
            leaked,
            sanitized
        );
    }
    assert!(sanitized.contains("HTTP 500"));
    assert!(sanitized.contains("ok=1"));

    let plain = "Google Cloud API HTTP 403: PERMISSION_DENIED on proj-demo";
    assert_eq!(sanitize_error_for_log(plain), plain);
}

#[test]
fn test_sanitize_error_for_log_redacts_escaped_json_secrets() {
    let raw = r#"HTTP 500 upstream message: "{\"access_token\":\"ya29.escaped-secret\",\"privateKeyData\":\"YmFzZTY0ZXNj\",\"refresh_token\":\"rt_esc_secret\",\"client_secret\":\"cs_esc_secret\",\"id_token\":\"id_esc_secret\",\"private_key\":\"raw_pk\\nline2\",\"status\":\"PERMISSION_DENIED\"}""#;

    let sanitized = sanitize_error_for_log(raw);
    for leaked in [
        "ya29.escaped-secret",
        "YmFzZTY0ZXNj",
        "rt_esc_secret",
        "cs_esc_secret",
        "id_esc_secret",
        "raw_pk",
        "line2",
    ] {
        assert!(
            !sanitized.contains(leaked),
            "expected escaped JSON secret '{}' to be redacted in: {}",
            leaked,
            sanitized
        );
    }
    assert!(sanitized.contains("HTTP 500"));
    assert!(sanitized.contains(r#"\"status\":\"PERMISSION_DENIED\""#));
    assert!(sanitized.contains(r#"\"access_token\":\"[REDACTED]\""#));
    assert!(sanitized.contains(r#"\"privateKeyData\":\"[REDACTED]\""#));
}

#[test]
fn test_sanitize_error_for_log_redacts_jwt_google_tokens_basic_and_truncated_json() {
    let jwt = "eyJhbGciOiJSUzI1NiIsInR5cCI6IkpXVCJ9.eyJpc3MiOiJzYUBkZW1vLmlhbS5nc2VydmljZWFjY291bnQuY29tIn0.signaturePayload1234567890";
    let raw = format!(
        "upstream err Basic dXNlcjpzZWNyZXRwYXNz token_raw=ya29.a0AfH6SMC_bare_access_token \
         refresh_raw=1//0gBareRefreshToken12345 assertion={jwt} \
         {{\"api_key\":\"AIzaSySecretKey123\",\"privateKeyData\":\"dHJ1bmNhdGVkX3NlY3JldA"
    );

    let sanitized = sanitize_error_for_log(&raw);
    for leaked in [
        "dXNlcjpzZWNyZXRwYXNz",
        "ya29.a0AfH6SMC_bare_access_token",
        "1//0gBareRefreshToken12345",
        jwt,
        "AIzaSySecretKey123",
        "dHJ1bmNhdGVkX3NlY3JldA",
    ] {
        assert!(
            !sanitized.contains(leaked),
            "expected '{}' to be redacted in: {}",
            leaked,
            sanitized
        );
    }
    assert!(sanitized.contains("Basic [REDACTED]"));
    assert!(sanitized.contains("[REDACTED_TOKEN]"));
}

#[test]
fn test_input_validators_project_ids_prefixes_emails_and_not_found() {
    use crate::sa_provision::helpers::{
        is_not_found_error, validate_gcp_project_id_input, validate_new_gcp_project_id,
        validate_org_group_email, validate_sa_name_prefix,
    };

    assert_eq!(
        validate_gcp_project_id_input("  proj-demo_1 ").unwrap(),
        "proj-demo_1"
    );
    assert!(validate_gcp_project_id_input("").is_err());
    assert!(validate_gcp_project_id_input("../escape").is_err());
    assert!(validate_gcp_project_id_input("proj with space").is_err());
    assert!(validate_gcp_project_id_input(&"a".repeat(64)).is_err());

    assert_eq!(
        validate_new_gcp_project_id("  My-Proj-01 ").unwrap(),
        "my-proj-01"
    );
    assert!(validate_new_gcp_project_id("short").is_err());
    assert!(validate_new_gcp_project_id("1starts-digit").is_err());
    assert!(validate_new_gcp_project_id("ends-with-dash-").is_err());
    assert!(validate_new_gcp_project_id("has_underscore").is_err());
    assert!(validate_new_gcp_project_id(&"a".repeat(31)).is_err());

    assert_eq!(validate_sa_name_prefix("   ").unwrap(), "sf-sa");
    assert_eq!(validate_sa_name_prefix(" custom-sa ").unwrap(), "custom-sa");
    assert!(validate_sa_name_prefix(&"p".repeat(65)).is_err());
    assert!(validate_sa_name_prefix("bad\nprefix").is_err());

    assert_eq!(
        validate_org_group_email(" sa-pool@example.com ").unwrap(),
        "sa-pool@example.com"
    );
    assert!(validate_org_group_email("").is_err());
    assert!(validate_org_group_email("pool@googlegroups.com").is_err());
    assert!(validate_org_group_email("owner@gmail.com").is_err());
    assert!(validate_org_group_email("bad/path@example.com").is_err());
    assert!(validate_org_group_email("bad@example..com").is_err());

    assert!(!is_valid_group_email_for_revoke("bad\r\n@example.com"));
    assert!(!is_valid_group_email_for_revoke("bad/seg@example.com"));
    assert!(!is_valid_group_email_for_revoke("bad@.example.com"));
    assert!(!is_valid_group_email_for_revoke("bad@example.com."));
    assert!(!is_valid_group_email_for_revoke(&format!(
        "{}@example.com",
        "a".repeat(250)
    )));

    assert!(is_not_found_error("Google Cloud API HTTP 404: NOT_FOUND"));
    assert!(is_not_found_error(
        "{\"code\":404,\"status\":\"NOT_FOUND\"}"
    ));
    assert!(!is_not_found_error("HTTP 403 PERMISSION_DENIED"));
}
