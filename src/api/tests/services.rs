use super::*;

#[test]
fn test_drive_role_normalization_and_hierarchy_rank() {
    assert_eq!(normalize_drive_role_target("reader"), Some("reader"));
    assert_eq!(normalize_drive_role_target("viewer"), Some("reader"));
    assert_eq!(normalize_drive_role_target("commenter"), Some("commenter"));
    assert_eq!(normalize_drive_role_target("writer"), Some("writer"));
    assert_eq!(normalize_drive_role_target("contributor"), Some("writer"));
    assert_eq!(
        normalize_drive_role_target("fileOrganizer"),
        Some("fileOrganizer")
    );
    assert_eq!(
        normalize_drive_role_target("content_manager"),
        Some("fileOrganizer")
    );
    assert_eq!(normalize_drive_role_target("organizer"), Some("organizer"));
    assert_eq!(normalize_drive_role_target("manager"), Some("organizer"));
    assert_eq!(normalize_drive_role_target("remove"), Some("remove"));
    assert_eq!(normalize_drive_role_target("owner"), None);
    assert_eq!(normalize_drive_role_target(""), None);

    assert!(drive_role_rank("manager") > drive_role_rank("fileOrganizer"));
    assert!(drive_role_rank("content_manager") > drive_role_rank("writer"));
    assert!(drive_role_rank("contributor") > drive_role_rank("commenter"));
    assert!(drive_role_rank("commenter") > drive_role_rank("viewer"));
    assert!(drive_role_rank("viewer") > drive_role_rank("remove"));
    assert_eq!(drive_role_rank("no_access"), 0);
}

#[test]
fn test_classify_audit_token_error_dead_vs_transient() {
    let (st1, _) = classify_audit_token_error(
        true,
        "SA 令牌交换失败 HTTP 400: {\"error\":\"invalid_grant\",\"error_description\":\"Invalid JWT Signature.\"}",
    );
    assert_eq!(st1, "dead");

    let (st2, _) = classify_audit_token_error(
        false,
        "OAuth token refresh failed HTTP 400: {\"error\":\"invalid_grant\",\"error_description\":\"Token has been expired or revoked.\"}",
    );
    assert_eq!(st2, "dead");

    let (st3, _) = classify_audit_token_error(
        true,
        "error sending request for url (https://oauth2.googleapis.com/token): operation timed out",
    );
    assert_eq!(st3, "transient_error");

    let (st4, _) = classify_audit_token_error(false, "Google OAuth HTTP 503 Service Unavailable");
    assert_eq!(st4, "transient_error");
}
