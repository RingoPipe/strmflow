use crate::gdrive::*;
use crate::models::DrivePermissionBrief;
use serde_json::json;

#[test]
fn test_classify_drive_capabilities_all_roles() {
    // Shared Drive roles
    assert_eq!(
        GoogleDriveHub::classify_drive_capabilities(
            &json!({"canManageMembers": true, "canTrashChildren": true, "canAddChildren": true}),
            true
        ),
        ("manager".to_string(), true, true, true)
    );
    assert_eq!(
        GoogleDriveHub::classify_drive_capabilities(
            &json!({"canManageMembers": false, "canTrashChildren": true, "canMoveChildrenWithinDrive": true, "canAddChildren": true}),
            true
        ),
        ("content_manager".to_string(), true, true, true)
    );
    assert_eq!(
        GoogleDriveHub::classify_drive_capabilities(
            &json!({"canManageMembers": false, "canTrashChildren": false, "canDeleteChildren": false, "canMoveChildrenWithinDrive": false, "canAddChildren": true}),
            true
        ),
        ("contributor".to_string(), true, true, false)
    );
    assert_eq!(
        GoogleDriveHub::classify_drive_capabilities(
            &json!({"canAddChildren": false, "canComment": true}),
            true
        ),
        ("commenter".to_string(), true, false, false)
    );
    assert_eq!(
        GoogleDriveHub::classify_drive_capabilities(
            &json!({"canAddChildren": false, "canComment": false, "canListChildren": true}),
            true
        ),
        ("viewer".to_string(), true, false, false)
    );
    // Personal Drive
    assert_eq!(
        GoogleDriveHub::classify_drive_capabilities(
            &json!({"canEdit": true, "canTrashChildren": true}),
            false
        ),
        ("manager".to_string(), true, true, true)
    );
}

#[test]
fn test_sa_provision_helpers_scopes_ids_headroom_and_revoke_isolation() {
    // 1. OAuth scope modes cover all 5 modes cleanly
    assert_eq!(
        GoogleDriveHub::oauth_scope_for_mode("readonly"),
        "https://www.googleapis.com/auth/drive.readonly"
    );
    assert_eq!(
        GoogleDriveHub::oauth_scope_for_mode("readwrite"),
        "https://www.googleapis.com/auth/drive"
    );
    assert!(GoogleDriveHub::oauth_scope_for_mode("gcp_sa_builder").contains("cloud-platform"));
    assert!(
        GoogleDriveHub::oauth_scope_for_mode("org_group_admin").contains("admin.directory.group")
    );
    assert!(
        GoogleDriveHub::oauth_scope_for_mode("org_group_admin").contains("cloud-identity.groups")
    );
    let full = GoogleDriveHub::oauth_scope_for_mode("full_admin_all");
    assert!(full.contains("/auth/drive ") && full.contains("cloud-platform"));

    // 2. SA prefix sanitization & non-colliding ID planning (6..=30 chars)
    assert_eq!(GoogleDriveHub::sanitize_sa_prefix("  My_SA!!  "), "my-sa");
    assert_eq!(GoogleDriveHub::sanitize_sa_prefix("123"), "sf-123");
    let mut existing = HashSet::new();
    existing.insert("sf-node-01@proj.iam.gserviceaccount.com".to_string());
    existing.insert("sf-node-03@proj.iam.gserviceaccount.com".to_string());
    let planned = GoogleDriveHub::plan_next_sa_ids("sf-node", 3, &existing);
    assert_eq!(planned, vec!["sf-node-02", "sf-node-04", "sf-node-05"]);
    assert!(planned.iter().all(|id| id.len() >= 6 && id.len() <= 30));

    // 3. Shared Drive 600-member headroom safety guard (safe cap 595)
    assert_eq!(
        GoogleDriveHub::check_drive_member_headroom(22, 20, 595).unwrap(),
        553
    );
    assert!(GoogleDriveHub::check_drive_member_headroom(580, 20, 595).is_err());

    // 4. Strict revoke email isolation: never touches managers or unrelated accounts
    let perms = vec![
        DrivePermissionBrief {
            id: "p_mgr".into(),
            perm_type: "user".into(),
            role: "organizer".into(),
            email_address: "owner@gmail.com".into(),
            display_name: "Manager".into(),
        },
        DrivePermissionBrief {
            id: "p_sa1".into(),
            perm_type: "user".into(),
            role: "fileOrganizer".into(),
            email_address: "sf-node-01@proj.iam.gserviceaccount.com".into(),
            display_name: "SA 1".into(),
        },
        DrivePermissionBrief {
            id: "p_grp".into(),
            perm_type: "group".into(),
            role: "reader".into(),
            email_address: "sa-pool@example.com".into(),
            display_name: "SA Group".into(),
        },
    ];
    let mut targets = HashSet::new();
    targets.insert("SF-NODE-01@PROJ.IAM.GSERVICEACCOUNT.COM".to_string());
    let matched = GoogleDriveHub::match_permissions_for_revoke(&perms, &targets);
    assert_eq!(matched.len(), 1);
    assert_eq!(matched[0].id, "p_sa1");

    // 5. Friendly Chinese error translation for GCP Scope & Service Disabled errors
    let scope_err = GoogleDriveHub::format_google_api_hard_error(
        "https://cloudresourcemanager.googleapis.com/v1/projects",
        403,
        r#"{"error":{"reason":"ACCESS_TOKEN_SCOPE_INSUFFICIENT"}}"#,
    );
    assert!(scope_err.contains("cloud-platform") && scope_err.contains("授权 GCP 建号账号"));
    let disabled_err = GoogleDriveHub::format_google_api_hard_error(
        "https://iam.googleapis.com/v1/projects/p1/serviceAccounts",
        403,
        r#"{"error":{"reason":"SERVICE_DISABLED","message":"Enable at https://console.developers.google.com/apis/api/iam.googleapis.com/overview?project=123"}}"#,
    );
    assert!(
        disabled_err.contains("尚未启用") && disabled_err.contains("console.developers.google.com")
    );

    // 6. Cleanup safety guards: system SAs rejected, project ID inferred, free group URL, GCP display name sanitized
    assert!(GoogleDriveHub::is_user_managed_sa_email(
        "sf-node-01@demo-sa-pool.iam.gserviceaccount.com"
    ));
    assert!(!GoogleDriveHub::is_user_managed_sa_email(
        "123456-compute@developer.gserviceaccount.com"
    ));
    assert!(!GoogleDriveHub::is_user_managed_sa_email(
        "service-123456@gcp-sa-drive.iam.gserviceaccount.com"
    ));
    assert!(!GoogleDriveHub::is_user_managed_sa_email("owner@gmail.com"));
    assert_eq!(
        GoogleDriveHub::extract_gcp_project_from_sa_email(
            "sf-node-01@demo-sa-pool.iam.gserviceaccount.com"
        ),
        Some("demo-sa-pool".to_string())
    );
    assert!(GoogleDriveHub::is_free_google_group_email(
        "My-Pool@GoogleGroups.com"
    ));
    assert!(!GoogleDriveHub::is_free_google_group_email(
        "sa-pool@example.com"
    ));
    assert_eq!(
        GoogleDriveHub::free_google_group_manage_url("my-pool@googlegroups.com"),
        "https://groups.google.com/g/my-pool/members"
    );
    assert_eq!(
        GoogleDriveHub::sanitize_gcp_project_display_name(
            "StrmFlow SA Pool [test]!",
            "strmflow-sa-pool-123"
        ),
        "StrmFlow SA Pool test !"
    );
}
