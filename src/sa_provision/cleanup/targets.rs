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

        let mut req_with_flag = empty_req();
        req_with_flag.delete_local_sas = true;
        assert!(validate_cleanup_req(&req_with_flag).is_ok());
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
}
