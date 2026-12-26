use crate::models::{AccountPool, GoogleAccount, SaCleanupReq};
use crate::sa_provision::SaProvisionService;
use anyhow::{bail, Result};
use std::collections::HashSet;

pub(super) fn validate_cleanup_req(req: &SaCleanupReq) -> Result<()> {
    if !req.revoke_drive_permissions
        && !req.remove_from_org_group
        && !req.delete_org_group
        && !req.delete_gcp_sas
        && !req.delete_local_sas
        && !req.delete_pool
    {
        bail!("请至少勾选一项要清理的目标（共享盘权限、域名群组、GCP 云端 SA 或本地记录）");
    }
    Ok(())
}

pub(super) fn is_individual_sa_mode(req: &SaCleanupReq) -> bool {
    req.pool_id.trim().is_empty() && !req.account_ids.is_empty()
}

impl SaProvisionService {
    pub(super) async fn resolve_cleanup_targets(
        &self,
        req: &SaCleanupReq,
    ) -> Result<(Option<AccountPool>, Vec<GoogleAccount>, HashSet<String>)> {
        let pool_id = req.pool_id.trim().to_string();
        let initial_acc_ids = req.account_ids.clone();
        self.db
            .run_blocking(move |db| {
                let pool_opt = if !pool_id.is_empty() {
                    db.get_pool(&pool_id)?
                } else {
                    None
                };
                let mut acc_ids: Vec<String> = initial_acc_ids;
                if let Some(ref p) = pool_opt {
                    for aid in &p.account_ids {
                        if !acc_ids.contains(aid) {
                            acc_ids.push(aid.clone());
                        }
                    }
                }
                let mut target_sa_accounts: Vec<GoogleAccount> = Vec::new();
                let mut target_sa_emails_lower: HashSet<String> = HashSet::new();
                for aid in &acc_ids {
                    let Some(acc) = db.get_account(aid.trim())? else {
                        continue;
                    };
                    if acc.is_service_account() && !acc.email.trim().is_empty() {
                        target_sa_emails_lower.insert(acc.email.trim().to_lowercase());
                        target_sa_accounts.push(acc);
                    }
                }
                Ok((pool_opt, target_sa_accounts, target_sa_emails_lower))
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::{is_individual_sa_mode, validate_cleanup_req};
    use crate::models::SaCleanupReq;

    fn empty_req() -> SaCleanupReq {
        serde_json::from_str("{}").expect("empty JSON deserializes to default SaCleanupReq")
    }

    #[test]
    fn test_validate_cleanup_req_rejects_empty_flags() {
        let req = empty_req();
        assert!(validate_cleanup_req(&req).is_err());

        for toggle in [
            |r: &mut SaCleanupReq| r.revoke_drive_permissions = true,
            |r: &mut SaCleanupReq| r.remove_from_org_group = true,
            |r: &mut SaCleanupReq| r.delete_org_group = true,
            |r: &mut SaCleanupReq| r.delete_gcp_sas = true,
            |r: &mut SaCleanupReq| r.delete_local_sas = true,
            |r: &mut SaCleanupReq| r.delete_pool = true,
        ] {
            let mut req_with_flag = empty_req();
            toggle(&mut req_with_flag);
            assert!(validate_cleanup_req(&req_with_flag).is_ok());
        }
    }

    #[test]
    fn test_is_individual_sa_mode_requires_empty_pool_and_non_empty_accounts() {
        let mut indiv = empty_req();
        indiv.pool_id = "   ".into();
        indiv.account_ids = vec!["acc-1".into()];
        assert!(is_individual_sa_mode(&indiv));

        let mut with_pool = empty_req();
        with_pool.pool_id = "pool-1".into();
        with_pool.account_ids = vec!["acc-1".into()];
        assert!(!is_individual_sa_mode(&with_pool));

        let empty_both = empty_req();
        assert!(!is_individual_sa_mode(&empty_both));
    }

    #[tokio::test]
    async fn test_resolve_cleanup_targets_deduplicates_and_filters_non_sa_accounts() {
        use crate::db::Database;
        use crate::gdrive::GoogleDriveHub;
        use crate::job_control::JobControl;
        use crate::models::{AccountPool, GoogleAccount, GoogleAuthType, PoolScheduleStrategy};
        use crate::sa_provision::{SaProvisionJobGuard, SaProvisionRuntime, SaProvisionService};
        use chrono::Utc;
        use std::sync::Arc;

        struct NoopRuntime;
        impl SaProvisionRuntime for NoopRuntime {
            fn begin_job(
                &self,
                _kind: &str,
                _target_id: &str,
                _target_name: &str,
                _action_label: &str,
                _phase: &str,
            ) -> SaProvisionJobGuard {
                SaProvisionJobGuard::new("noop", Arc::new(JobControl::new()), None)
            }
            fn has_active_job(&self, _kind: &str, _target_id: &str) -> bool {
                false
            }
            fn update_job_progress(
                &self,
                _job_id: &str,
                _phase: String,
                _processed: usize,
                _total: Option<usize>,
            ) {
            }
            fn emit_log(&self, _level: &str, _scope: &str, _message: String) {}
        }

        let make_acc = |id: &str, email: &str, is_sa: bool| GoogleAccount {
            id: id.into(),
            name: id.into(),
            email: email.into(),
            auth_type: if is_sa {
                GoogleAuthType::ServiceAccount
            } else {
                GoogleAuthType::OAuth
            },
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: "proj-1".into(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: is_sa,
            created_at: Utc::now(),
        };

        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("cleanup_targets.db")).unwrap();
        let bdb = db.blocking();
        bdb.upsert_account(&make_acc(
            "sa-1",
            " SA-1@Demo.IAM.gserviceaccount.com ",
            true,
        ))
        .unwrap();
        bdb.upsert_account(&make_acc("sa-2", "sa-2@demo.iam.gserviceaccount.com", true))
            .unwrap();
        bdb.upsert_account(&make_acc("sa-blank", "   ", true))
            .unwrap();
        bdb.upsert_account(&make_acc("oauth-1", "owner@example.com", false))
            .unwrap();
        bdb.upsert_pool(&AccountPool {
            id: "pool-1".into(),
            name: "Pool 1".into(),
            description: String::new(),
            account_ids: vec![
                "sa-1".into(),
                "sa-2".into(),
                "sa-blank".into(),
                "oauth-1".into(),
                "missing-id".into(),
            ],
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 4,
            cooldown_base_secs: 15,
            created_at: Utc::now(),
        })
        .unwrap();

        let svc = SaProvisionService::new(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            Arc::new(NoopRuntime),
        );

        let mut req = empty_req();
        req.pool_id = "  pool-1  ".into();
        req.account_ids = vec!["sa-1".into(), "  oauth-1 ".into()];

        let (pool_opt, accounts, emails_lower) = svc.resolve_cleanup_targets(&req).await.unwrap();
        assert_eq!(pool_opt.expect("pool should resolve").id, "pool-1");
        let ids: Vec<&str> = accounts.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, vec!["sa-1", "sa-2"]);
        assert!(emails_lower.contains("sa-1@demo.iam.gserviceaccount.com"));
        assert!(emails_lower.contains("sa-2@demo.iam.gserviceaccount.com"));
        assert_eq!(emails_lower.len(), 2);

        let mut missing_pool_req = empty_req();
        missing_pool_req.pool_id = "nonexistent-pool".into();
        missing_pool_req.account_ids = vec!["  sa-2  ".into()];
        let (pool_opt2, accounts2, emails2) = svc
            .resolve_cleanup_targets(&missing_pool_req)
            .await
            .unwrap();
        assert!(pool_opt2.is_none());
        assert_eq!(accounts2.len(), 1);
        assert!(emails2.contains("sa-2@demo.iam.gserviceaccount.com"));
    }
}
