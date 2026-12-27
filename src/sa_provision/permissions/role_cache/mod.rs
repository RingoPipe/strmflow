mod collect;
mod permit;

#[cfg(test)]
mod tests;

use crate::job_control::JobControl;
use crate::models::{AccountDriveRole, DriveRecord, GoogleAccount};
use crate::sa_provision::SaProvisionService;
use anyhow::Result;
use std::collections::HashSet;
use std::sync::Arc;
use tokio::sync::Semaphore;

const ROLE_PROBE_CONCURRENCY: usize = 12;
const MAX_ROLE_PROBES: usize = 10_000;
const ROLE_UPSERT_BATCH_SIZE: usize = 250;

impl SaProvisionService {
    pub(crate) async fn refresh_sa_drive_role_cache(
        &self,
        target_drives: &[DriveRecord],
        target_accounts: &[GoogleAccount],
        control: Option<&JobControl>,
    ) -> Result<()> {
        if target_drives.is_empty() || target_accounts.is_empty() {
            return Ok(());
        }
        let sem = Arc::new(Semaphore::new(ROLE_PROBE_CONCURRENCY));
        let mut join_set = tokio::task::JoinSet::new();
        let mut seen_pairs: HashSet<(&str, &str)> = HashSet::new();
        let mut roles: Vec<AccountDriveRole> = Vec::new();
        let mut cancelled = false;
        let mut capped = false;
        'outer: for drv in target_drives {
            for acc in target_accounts {
                if !seen_pairs.insert((drv.drive_id.as_str(), acc.id.as_str())) {
                    continue;
                }
                if seen_pairs.len() > MAX_ROLE_PROBES {
                    capped = true;
                    break 'outer;
                }
                while let Some(res) = join_set.try_join_next() {
                    if let Ok(role) = res {
                        roles.push(role);
                    }
                }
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
        if capped {
            tracing::warn!(
                max_probes = MAX_ROLE_PROBES,
                drives = target_drives.len(),
                accounts = target_accounts.len(),
                "Role cache probe fan-out reached safety cap; truncating remaining probes"
            );
        }
        if cancelled {
            join_set.abort_all();
            return Ok(());
        }
        let Some(remaining_roles) = collect::collect_probe_roles(&mut join_set, control).await
        else {
            return Ok(());
        };
        roles.extend(remaining_roles);
        for chunk in roles.chunks(ROLE_UPSERT_BATCH_SIZE) {
            if control.is_some_and(JobControl::is_cancelled) {
                return Ok(());
            }
            if let Err(err) = self.db.upsert_account_drive_roles_batch(chunk).await {
                tracing::warn!(
                    role_count = chunk.len(),
                    error = %crate::sa_provision::helpers::sanitize_error_for_log(&format!("{:#}", err)),
                    "Failed to persist refreshed SA drive role cache batch"
                );
            }
        }
        Ok(())
    }
}
