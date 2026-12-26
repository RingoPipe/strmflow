#![warn(clippy::too_many_lines)]

mod briefs;
mod cleanup;
mod provision;
mod revoke;

pub use briefs::{DriveAdminCheckItem, DrivePermissionBrief, GcpProjectBrief, OrgGroupBrief};
pub use cleanup::{
    GcpSaCleanupItem, LocalSaCleanupItem, OrgGroupCleanupMemberItem, SaCleanupReport, SaCleanupReq,
};
pub use provision::{SaProvisionRunReport, SaProvisionRunReq, SaProvisionStepLog};
pub use revoke::{SaProvisionRevokeReport, SaProvisionRevokeReq, SaRevokeItem};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sa_provision_run_req_defaults() {
        let req: SaProvisionRunReq =
            serde_json::from_str("{}").expect("empty SaProvisionRunReq should deserialize");
        assert!(!req.generate_sas);
        assert!(req.read_only_lock);
        assert!(req.create_group_if_missing);
        assert!(req.grant_group_to_drives);
        assert_eq!(req.sa_count, 0);
        assert!(req.qps_limit.is_none());
        assert!(req.account_ids.is_empty());
        assert!(req.drive_ids.is_empty());
    }

    #[test]
    fn test_sa_provision_revoke_req_defaults() {
        let raw = r#"{"drive_admin_account_id":"acc-1","drive_ids":["drv-1"]}"#;
        let req: SaProvisionRevokeReq =
            serde_json::from_str(raw).expect("minimal SaProvisionRevokeReq should deserialize");
        assert_eq!(req.drive_admin_account_id, "acc-1");
        assert_eq!(req.drive_ids, vec!["drv-1"]);
        assert!(req.dry_run);
        assert!(req.pool_id.is_empty());
        assert!(req.account_ids.is_empty());
        assert!(req.group_email.is_empty());
    }

    #[test]
    fn test_sa_provision_run_req_all_defaults_and_overrides() {
        let empty: SaProvisionRunReq =
            serde_json::from_str("{}").expect("empty SaProvisionRunReq should deserialize");
        assert!(empty.gcp_account_id.is_empty());
        assert!(empty.project_id.is_empty());
        assert!(!empty.create_new_project);
        assert!(empty.new_project_name.is_empty());
        assert!(empty.sa_name_prefix.is_empty());
        assert!(empty.pool_id.is_empty());
        assert!(empty.new_pool_name.is_empty());
        assert!(empty.auth_mode.is_empty());
        assert!(empty.org_group_account_id.is_empty());
        assert!(empty.group_email.is_empty());
        assert!(empty.group_name.is_empty());
        assert!(empty.drive_admin_account_id.is_empty());
        assert!(empty.drive_role.is_empty());

        let raw = r#"{
            "generate_sas": true,
            "gcp_account_id": "gcp-1",
            "project_id": "proj-1",
            "create_new_project": true,
            "new_project_name": "StrmFlow Pool",
            "sa_count": 25,
            "sa_name_prefix": "sf-sa",
            "read_only_lock": false,
            "qps_limit": 4.5,
            "pool_id": "pool-1",
            "new_pool_name": "Main Pool",
            "account_ids": ["a1", "a2"],
            "auth_mode": "org_group",
            "org_group_account_id": "org-1",
            "group_email": "sa@example.com",
            "group_name": "SA Group",
            "create_group_if_missing": false,
            "drive_admin_account_id": "adm-1",
            "drive_ids": ["d1", "d2"],
            "drive_role": "reader",
            "grant_group_to_drives": false
        }"#;
        let req: SaProvisionRunReq =
            serde_json::from_str(raw).expect("full SaProvisionRunReq should deserialize");
        assert!(req.generate_sas);
        assert_eq!(req.gcp_account_id, "gcp-1");
        assert_eq!(req.project_id, "proj-1");
        assert!(req.create_new_project);
        assert_eq!(req.new_project_name, "StrmFlow Pool");
        assert_eq!(req.sa_count, 25);
        assert_eq!(req.sa_name_prefix, "sf-sa");
        assert!(!req.read_only_lock);
        assert_eq!(req.qps_limit, Some(4.5));
        assert_eq!(req.pool_id, "pool-1");
        assert_eq!(req.new_pool_name, "Main Pool");
        assert_eq!(req.account_ids, vec!["a1", "a2"]);
        assert_eq!(req.auth_mode, "org_group");
        assert_eq!(req.org_group_account_id, "org-1");
        assert_eq!(req.group_email, "sa@example.com");
        assert_eq!(req.group_name, "SA Group");
        assert!(!req.create_group_if_missing);
        assert_eq!(req.drive_admin_account_id, "adm-1");
        assert_eq!(req.drive_ids, vec!["d1", "d2"]);
        assert_eq!(req.drive_role, "reader");
        assert!(!req.grant_group_to_drives);

        let null_qps: SaProvisionRunReq =
            serde_json::from_str(r#"{"qps_limit":null}"#).expect("null qps_limit should parse");
        assert!(null_qps.qps_limit.is_none());

        assert!(serde_json::from_str::<SaProvisionRunReq>(r#"{"sa_count":-1}"#).is_err());
    }

    #[test]
    fn test_sa_provision_report_and_step_log_defaults_and_roundtrip() {
        let step = SaProvisionStepLog::default();
        assert!(step.stage.is_empty());
        assert!(!step.ok);
        assert!(step.message.is_empty());

        let empty_report = SaProvisionRunReport::default();
        assert!(empty_report.project_id.is_empty());
        assert_eq!(empty_report.created_sa_count, 0);
        assert!(!empty_report.cancelled);
        assert_eq!(empty_report.duration_ms, 0);
        assert!(empty_report.steps.is_empty());
        assert!(empty_report.errors.is_empty());

        let populated = SaProvisionRunReport {
            project_id: "proj-42".to_string(),
            pool_id: "pool-7".to_string(),
            auth_mode: "direct_sa".to_string(),
            created_sa_count: 2,
            created_sa_emails: vec!["sa1@p.iam.gserviceaccount.com".to_string()],
            target_sa_emails: vec![
                "sa1@p.iam.gserviceaccount.com".to_string(),
                "sa2@p.iam.gserviceaccount.com".to_string(),
            ],
            group_email: "pool@example.com".to_string(),
            group_members_added: 1,
            group_members_skipped: 1,
            drive_perms_created: 2,
            drive_perms_updated: 1,
            drive_perms_skipped: 0,
            cancelled: true,
            duration_ms: u128::from(u64::MAX) + 7,
            steps: vec![SaProvisionStepLog {
                stage: "create_sas".to_string(),
                ok: true,
                message: "created 2".to_string(),
            }],
            errors: vec!["partial timeout".to_string()],
        };
        let json = serde_json::to_string(&populated).expect("report should serialize");
        let parsed: SaProvisionRunReport =
            serde_json::from_str(&json).expect("report should deserialize");
        assert_eq!(parsed.project_id, "proj-42");
        assert_eq!(parsed.created_sa_count, 2);
        assert_eq!(parsed.target_sa_emails.len(), 2);
        assert!(parsed.cancelled);
        assert_eq!(parsed.duration_ms, u128::from(u64::MAX) + 7);
        assert_eq!(parsed.steps.len(), 1);
        assert!(parsed.steps[0].ok);
        assert_eq!(parsed.errors, vec!["partial timeout"]);
    }

    #[test]
    fn test_sa_provision_revoke_req_overrides_errors_and_report_roundtrip() {
        let missing_admin = r#"{"drive_ids":["drv-1"]}"#;
        assert!(serde_json::from_str::<SaProvisionRevokeReq>(missing_admin).is_err());

        let missing_drives = r#"{"drive_admin_account_id":"acc-1"}"#;
        assert!(serde_json::from_str::<SaProvisionRevokeReq>(missing_drives).is_err());

        let raw = r#"{
            "drive_admin_account_id": "acc-2",
            "drive_ids": ["drv-1", "drv-2"],
            "pool_id": "pool-9",
            "account_ids": ["sa-1"],
            "group_email": "grp@example.com",
            "dry_run": false
        }"#;
        let req: SaProvisionRevokeReq =
            serde_json::from_str(raw).expect("full SaProvisionRevokeReq should deserialize");
        assert_eq!(req.drive_admin_account_id, "acc-2");
        assert_eq!(req.drive_ids, vec!["drv-1", "drv-2"]);
        assert_eq!(req.pool_id, "pool-9");
        assert_eq!(req.account_ids, vec!["sa-1"]);
        assert_eq!(req.group_email, "grp@example.com");
        assert!(!req.dry_run);

        let default_report = SaProvisionRevokeReport::default();
        assert!(!default_report.dry_run);
        assert_eq!(default_report.matched, 0);
        assert_eq!(default_report.revoked, 0);
        assert!(default_report.items.is_empty());
        assert!(default_report.errors.is_empty());

        let report = SaProvisionRevokeReport {
            dry_run: false,
            matched: 2,
            revoked: 1,
            items: vec![SaRevokeItem {
                drive_id: "drv-1".to_string(),
                drive_name: "Media".to_string(),
                permission_id: "perm-1".to_string(),
                perm_type: "group".to_string(),
                email: "grp@example.com".to_string(),
                role: "reader".to_string(),
                revoked: true,
                error: String::new(),
            }],
            errors: vec!["perm-2 forbidden".to_string()],
        };
        let json = serde_json::to_string(&report).expect("revoke report should serialize");
        let parsed: SaProvisionRevokeReport =
            serde_json::from_str(&json).expect("revoke report should deserialize");
        assert_eq!(parsed.matched, 2);
        assert_eq!(parsed.revoked, 1);
        assert_eq!(parsed.items[0].permission_id, "perm-1");
        assert!(parsed.items[0].revoked);
        assert_eq!(parsed.errors, vec!["perm-2 forbidden"]);
    }

    #[test]
    fn test_sa_cleanup_req_defaults_overrides_and_errors() {
        let req: SaCleanupReq =
            serde_json::from_str("{}").expect("empty SaCleanupReq should deserialize");
        assert!(req.dry_run);
        assert!(req.pool_id.is_empty());
        assert!(req.account_ids.is_empty());
        assert!(!req.revoke_drive_permissions);
        assert!(req.drive_admin_account_id.is_empty());
        assert!(req.drive_ids.is_empty());
        assert!(req.group_email.is_empty());
        assert!(!req.remove_from_org_group);
        assert!(!req.delete_org_group);
        assert!(req.org_group_account_id.is_empty());
        assert!(!req.delete_gcp_sas);
        assert!(req.gcp_account_id.is_empty());
        assert!(!req.delete_local_sas);
        assert!(!req.delete_pool);

        let full = r#"{
            "dry_run": false,
            "pool_id": "pool-1",
            "account_ids": ["sa-1", "sa-2"],
            "revoke_drive_permissions": true,
            "drive_admin_account_id": "adm-1",
            "drive_ids": ["drv-1"],
            "group_email": "grp@example.com",
            "remove_from_org_group": true,
            "delete_org_group": true,
            "org_group_account_id": "org-1",
            "delete_gcp_sas": true,
            "gcp_account_id": "gcp-1",
            "delete_local_sas": true,
            "delete_pool": true
        }"#;
        let parsed: SaCleanupReq =
            serde_json::from_str(full).expect("full SaCleanupReq should deserialize");
        assert!(!parsed.dry_run);
        assert_eq!(parsed.pool_id, "pool-1");
        assert_eq!(parsed.account_ids, vec!["sa-1", "sa-2"]);
        assert!(parsed.revoke_drive_permissions);
        assert_eq!(parsed.drive_admin_account_id, "adm-1");
        assert_eq!(parsed.drive_ids, vec!["drv-1"]);
        assert_eq!(parsed.group_email, "grp@example.com");
        assert!(parsed.remove_from_org_group);
        assert!(parsed.delete_org_group);
        assert_eq!(parsed.org_group_account_id, "org-1");
        assert!(parsed.delete_gcp_sas);
        assert_eq!(parsed.gcp_account_id, "gcp-1");
        assert!(parsed.delete_local_sas);
        assert!(parsed.delete_pool);

        assert!(serde_json::from_str::<SaCleanupReq>(r#"{"dry_run":"yes"}"#).is_err());
    }

    #[test]
    fn test_sa_cleanup_items_and_report_defaults_and_roundtrip() {
        let member: OrgGroupCleanupMemberItem = serde_json::from_str(
            r#"{"group_email":"g@example.com","member_email":"m@example.com","removed":true}"#,
        )
        .expect("OrgGroupCleanupMemberItem should default error");
        assert!(member.removed);
        assert!(member.error.is_empty());

        let gcp_item: GcpSaCleanupItem = serde_json::from_str(
            r#"{"project_id":"p1","sa_email":"sa@p1.iam.gserviceaccount.com","exists_in_gcp":true,"deleted":false}"#,
        )
        .expect("GcpSaCleanupItem should default error");
        assert!(gcp_item.exists_in_gcp);
        assert!(!gcp_item.deleted);
        assert!(gcp_item.error.is_empty());

        let empty_report = SaCleanupReport::default();
        assert!(!empty_report.dry_run);
        assert!(!empty_report.cancelled);
        assert_eq!(empty_report.duration_ms, 0);
        assert_eq!(empty_report.total_matched, 0);
        assert_eq!(empty_report.total_executed, 0);
        assert!(empty_report.drive_items.is_empty());
        assert!(empty_report.org_group_members.is_empty());
        assert!(empty_report.gcp_sas.is_empty());
        assert!(empty_report.local_sas.is_empty());
        assert!(empty_report.unbound_drives.is_empty());
        assert!(empty_report.steps.is_empty());
        assert!(empty_report.errors.is_empty());

        let report = SaCleanupReport {
            dry_run: true,
            cancelled: false,
            duration_ms: 1234,
            total_matched: 3,
            total_executed: 0,
            drive_matched: 1,
            drive_revoked: 0,
            drive_items: vec![SaRevokeItem {
                drive_id: "d1".to_string(),
                drive_name: "Drive 1".to_string(),
                permission_id: "p1".to_string(),
                perm_type: "user".to_string(),
                email: "sa@p1.iam.gserviceaccount.com".to_string(),
                role: "reader".to_string(),
                revoked: false,
                error: String::new(),
            }],
            is_free_google_group: true,
            free_group_manage_url: "https://groups.google.com/g/pool/members".to_string(),
            org_group_email: "g@example.com".to_string(),
            org_group_members_matched: 1,
            org_group_members_removed: 0,
            org_group_members: vec![member],
            org_group_will_delete: true,
            org_group_deleted: false,
            gcp_sas_matched: 1,
            gcp_sas_deleted: 0,
            gcp_sas: vec![gcp_item],
            local_sas_matched: 1,
            local_sas_deleted: 0,
            local_sas: vec![LocalSaCleanupItem {
                account_id: "acc-sa-1".to_string(),
                name: "SA 1".to_string(),
                email: "sa@p1.iam.gserviceaccount.com".to_string(),
                shared_with_other_pools: true,
                used_as_drive_primary: false,
                will_delete: false,
                deleted: false,
            }],
            pool_will_delete: true,
            pool_deleted: false,
            unbound_drives: vec!["drv-9".to_string()],
            steps: vec![SaProvisionStepLog {
                stage: "plan".to_string(),
                ok: true,
                message: "dry run complete".to_string(),
            }],
            errors: Vec::new(),
        };
        let json = serde_json::to_string(&report).expect("cleanup report should serialize");
        let parsed: SaCleanupReport =
            serde_json::from_str(&json).expect("cleanup report should deserialize");
        assert!(parsed.dry_run);
        assert_eq!(parsed.duration_ms, 1234);
        assert!(parsed.is_free_google_group);
        assert_eq!(parsed.local_sas[0].account_id, "acc-sa-1");
        assert!(parsed.local_sas[0].shared_with_other_pools);
        assert!(!parsed.local_sas[0].will_delete);
        assert_eq!(parsed.unbound_drives, vec!["drv-9"]);
    }

    #[test]
    fn test_sa_briefs_serde_defaults_roundtrip_and_errors() {
        let proj_min: GcpProjectBrief = serde_json::from_str(
            r#"{"project_id":"p1","name":"Proj 1","lifecycle_state":"ACTIVE"}"#,
        )
        .expect("GcpProjectBrief should default optional fields");
        assert!(proj_min.existing_sa_count.is_none());
        assert!(proj_min.drive_api_enabled.is_none());

        let proj_full = GcpProjectBrief {
            project_id: "p2".to_string(),
            name: "Proj 2".to_string(),
            lifecycle_state: "ACTIVE".to_string(),
            existing_sa_count: Some(12),
            drive_api_enabled: Some(true),
        };
        let proj_roundtrip: GcpProjectBrief =
            serde_json::from_str(&serde_json::to_string(&proj_full).unwrap()).unwrap();
        assert_eq!(proj_roundtrip.existing_sa_count, Some(12));
        assert_eq!(proj_roundtrip.drive_api_enabled, Some(true));
        assert!(serde_json::from_str::<GcpProjectBrief>(r#"{"project_id":"p1"}"#).is_err());

        let perm = DrivePermissionBrief {
            id: "perm-9".to_string(),
            perm_type: "group".to_string(),
            role: "fileOrganizer".to_string(),
            email_address: "g@example.com".to_string(),
            display_name: "Pool Group".to_string(),
        };
        let perm_roundtrip: DrivePermissionBrief =
            serde_json::from_str(&serde_json::to_string(&perm).unwrap()).unwrap();
        assert_eq!(perm_roundtrip.id, "perm-9");
        assert_eq!(perm_roundtrip.role, "fileOrganizer");
        assert!(serde_json::from_str::<DrivePermissionBrief>(r#"{"id":"p"}"#).is_err());

        let check = DriveAdminCheckItem {
            drive_id: "drv-1".to_string(),
            drive_name: "Movies".to_string(),
            can_manage_members: false,
            domain_users_only: true,
            total_members: 100,
            group_members: 5,
            direct_sa_members: 20,
            remaining_slots: 500,
            already_present_count: 10,
            error: "insufficient permissions".to_string(),
        };
        let check_roundtrip: DriveAdminCheckItem =
            serde_json::from_str(&serde_json::to_string(&check).unwrap()).unwrap();
        assert!(!check_roundtrip.can_manage_members);
        assert!(check_roundtrip.domain_users_only);
        assert_eq!(check_roundtrip.remaining_slots, 500);
        assert_eq!(check_roundtrip.error, "insufficient permissions");
        assert!(serde_json::from_str::<DriveAdminCheckItem>(r#"{"drive_id":"d"}"#).is_err());

        let group_min: OrgGroupBrief =
            serde_json::from_str(r#"{"email":"g@example.com","name":"G"}"#)
                .expect("OrgGroupBrief should default direct_members_count");
        assert!(group_min.direct_members_count.is_none());

        let group_full = OrgGroupBrief {
            email: "g@example.com".to_string(),
            name: "G".to_string(),
            direct_members_count: Some(0),
        };
        let group_roundtrip: OrgGroupBrief =
            serde_json::from_str(&serde_json::to_string(&group_full).unwrap()).unwrap();
        assert_eq!(group_roundtrip.direct_members_count, Some(0));
        assert!(serde_json::from_str::<OrgGroupBrief>(r#"{"email":"g@example.com"}"#).is_err());
    }

    #[test]
    fn test_sa_requests_reject_invalid_numeric_and_type_boundaries() {
        assert!(serde_json::from_str::<SaProvisionRunReq>(r#"{"qps_limit":"fast"}"#).is_err());
        assert!(
            serde_json::from_str::<SaProvisionRunReq>(r#"{"account_ids":"not-a-list"}"#).is_err()
        );
        assert!(serde_json::from_str::<SaProvisionRevokeReq>(
            r#"{"drive_admin_account_id":"acc-1","drive_ids":"not-a-list"}"#
        )
        .is_err());
        assert!(serde_json::from_str::<SaCleanupReq>(r#"{"drive_ids":123}"#).is_err());

        let zero_sa: SaProvisionRunReq =
            serde_json::from_str(r#"{"sa_count":0,"qps_limit":0.0,"drive_ids":[]}"#)
                .expect("zero boundary values should deserialize");
        assert_eq!(zero_sa.sa_count, 0);
        assert_eq!(zero_sa.qps_limit, Some(0.0));
        assert!(zero_sa.drive_ids.is_empty());
    }
}
