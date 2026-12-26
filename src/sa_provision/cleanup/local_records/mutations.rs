use crate::models::{LocalSaCleanupItem, SaCleanupReport};
use crate::sa_provision::helpers::sanitize_error_for_log;
use crate::sa_provision::SaProvisionService;
use std::collections::HashSet;

impl SaProvisionService {
    pub(super) async fn execute_local_sa_deletions(
        &self,
        dry_run: bool,
        targets: &HashSet<String>,
        items: &mut [LocalSaCleanupItem],
        report: &mut SaCleanupReport,
    ) -> bool {
        if dry_run || targets.is_empty() {
            return false;
        }

        match self
            .db
            .cleanup_delete_accounts_tx(targets, false, false, "")
            .await
        {
            Ok(outcome) => {
                for target in &outcome.cleared_watches {
                    if target.watch.channel_id.is_empty() || target.watch.resource_id.is_empty() {
                        continue;
                    }
                    if let Some(acc) = target.account.as_ref() {
                        if let Err(err) = self
                            .gdrive
                            .drive()
                            .stop_watch_channel_interactive(
                                acc,
                                &target.watch.channel_id,
                                &target.watch.resource_id,
                            )
                            .await
                        {
                            tracing::warn!(
                                drive_id = %target.drive_id,
                                account_id = %acc.id,
                                channel_id = %target.watch.channel_id,
                                error = %sanitize_error_for_log(&err.to_string()),
                                "Best-effort remote watch channel teardown failed during SA cleanup"
                            );
                        }
                    }
                }
                let deleted_ids = outcome.deleted_accounts;
                let deleted_set: HashSet<&str> = deleted_ids.iter().map(String::as_str).collect();
                for aid in &deleted_ids {
                    self.gdrive.invalidate_account_cache(aid);
                }
                report.local_sas_deleted += deleted_ids.len();
                for item in items {
                    if deleted_set.contains(item.account_id.as_str()) {
                        item.deleted = true;
                    }
                }
                false
            }
            Err(e) => {
                report.errors.push(format!(
                    "批量删除本地 SA 失败: {}",
                    sanitize_error_for_log(&e.to_string())
                ));
                true
            }
        }
    }

    pub(super) async fn delete_local_pool(
        &self,
        target_pid: &str,
        report: &mut SaCleanupReport,
    ) -> bool {
        match self.db.delete_pool(target_pid).await {
            Ok(()) => {
                report.pool_deleted = true;
                false
            }
            Err(e) => {
                report.errors.push(format!(
                    "删除本地号池失败: {}",
                    sanitize_error_for_log(&e.to_string())
                ));
                true
            }
        }
    }
}
