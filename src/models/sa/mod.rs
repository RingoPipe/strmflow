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
}
