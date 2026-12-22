use crate::sa_provision::helpers::{is_retryable_sa_key_error, normalize_drive_perm_role};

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
