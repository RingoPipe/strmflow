mod collect;
mod permit;

#[cfg(test)]
mod tests;

use crate::job_control::JobControl;
use crate::models::{DriveRecord, GoogleAccount};
use crate::sa_provision::SaProvisionService;
use anyhow::Result;
use std::sync::Arc;
use tokio::sync::Semaphore;

const ROLE_PROBE_CONCURRENCY: usize = 12;

impl SaProvisionService {
    pub(crate) async fn refresh_sa_drive_role_cache(
        &self,
        target_drives: &[DriveRecord],
        target_accounts: &[GoogleAccount],
        control: Option<&JobControl>,
    ) -> Result<()> {
        let sem = Arc::new(Semaphore::new(ROLE_PROBE_CONCURRENCY));
        let mut join_set = tokio::task::JoinSet::new();
        let mut cancelled = false;
        'outer: for drv in target_drives {
            for acc in target_accounts {
                let Some(permit) = permit::acquire_probe_permit_cancellable(&sem, control).await?
                else {
                    cancelled = true;
                    break 'outer;
                };
                let hub = self.gdrive.clone();
                let acc_c = acc.clone();
                let did = drv.drive_id.clone();
                let is_td = drv.is_team_drive;
                join_set.spawn(async move {
                    let _p = permit;
                    hub.drive()
                        .probe_account_drive_role(&acc_c, &did, is_td)
                        .await
                });
            }
        }
        if cancelled {
            join_set.abort_all();
            return Ok(());
        }
        let Some(roles) = collect::collect_probe_roles(&mut join_set, control).await else {
            return Ok(());
        };
        if !roles.is_empty() {
            if let Err(err) = self.db.upsert_account_drive_roles_batch(&roles).await {
                tracing::warn!(
                    role_count = roles.len(),
                    error = %crate::sa_provision::helpers::sanitize_error_for_log(&err.to_string()),
                    "Failed to persist refreshed SA drive role cache batch"
                );
            }
        }
        Ok(())
    }
}
