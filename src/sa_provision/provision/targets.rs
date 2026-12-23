use crate::models::{DriveRecord, GoogleAccount, SaProvisionRunReport, SaProvisionRunReq};
use crate::sa_provision::SaProvisionService;
use anyhow::Result;
use std::collections::HashSet;

impl SaProvisionService {
    pub(super) async fn resolve_provision_target_sas(
        &self,
        req: &SaProvisionRunReq,
        created_ids: &[String],
        report: &mut SaProvisionRunReport,
    ) -> Result<Vec<GoogleAccount>> {
        let mut target_account_ids: Vec<String> = Vec::new();
        if !created_ids.is_empty() {
            target_account_ids.extend(created_ids.iter().cloned());
        } else {
            if !req.pool_id.trim().is_empty() {
                if let Some(pool) = self.db.get_pool(req.pool_id.trim()).await? {
                    report.pool_id = pool.id.clone();
                    target_account_ids.extend(pool.account_ids);
                }
            }
            for aid in &req.account_ids {
                let t = aid.trim();
                if !t.is_empty() && !target_account_ids.iter().any(|x| x == t) {
                    target_account_ids.push(t.to_string());
                }
            }
        }

        let (target_accounts, target_emails) = self
            .db
            .run_blocking(move |db| {
                let mut target_accounts: Vec<GoogleAccount> = Vec::new();
                let mut target_emails: Vec<String> = Vec::new();
                let mut seen_emails = HashSet::new();
                for aid in &target_account_ids {
                    let Some(acc) = db.get_account(aid)? else {
                        continue;
                    };
                    if !acc.is_service_account() || acc.email.trim().is_empty() {
                        continue;
                    }
                    let low = acc.email.trim().to_lowercase();
                    if seen_emails.insert(low) {
                        target_emails.push(acc.email.trim().to_string());
                        target_accounts.push(acc);
                    }
                }
                Ok((target_accounts, target_emails))
            })
            .await?;
        report.target_sa_emails.extend(target_emails);
        Ok(target_accounts)
    }

    pub(super) async fn resolve_provision_target_drives(
        &self,
        req: &SaProvisionRunReq,
    ) -> Result<Vec<DriveRecord>> {
        let all_drives = self.db.list_drives().await?;
        Ok(req
            .drive_ids
            .iter()
            .filter_map(|did| {
                all_drives
                    .iter()
                    .find(|d| d.drive_id == did.trim())
                    .cloned()
            })
            .collect())
    }
}
