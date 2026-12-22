use super::CleanupFailureTracker;
use crate::models::{
    AccountPool, DriveRecord, GoogleAccount, LocalSaCleanupItem, SaCleanupReport, SaCleanupReq,
    SaProvisionStepLog,
};
use crate::sa_provision::SaProvisionService;
use anyhow::Result;
use std::collections::HashSet;

struct LocalCleanupSnapshot<'a> {
    all_pools: &'a [AccountPool],
    all_drives: &'a [DriveRecord],
}

impl SaProvisionService {
    pub(super) async fn cleanup_stage_4_local_records(
        &self,
        req: &SaCleanupReq,
        pool_opt: Option<&AccountPool>,
        is_individual_sa_mode: bool,
        target_sa_accounts: &[GoogleAccount],
        failure_tracker: &CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) -> Result<()> {
        let (all_pools, all_drives) = self
            .db
            .run_blocking(|db| Ok((db.list_pools()?, db.list_drives()?)))
            .await?;
        let target_pid = req.pool_id.trim();

        let snapshot = LocalCleanupSnapshot {
            all_pools: &all_pools,
            all_drives: &all_drives,
        };
        let (retained_blocked, local_delete_failed) = if req.delete_local_sas {
            self.cleanup_local_sa_accounts(
                req,
                is_individual_sa_mode,
                target_sa_accounts,
                &snapshot,
                failure_tracker,
                report,
            )
            .await
        } else {
            (0, false)
        };

        let pool_blocked_by_upstream =
            failure_tracker.blocks_pool_deletion() || retained_blocked > 0;
        let mut pool_skipped_due_to_upstream = false;
        let mut pool_skipped_due_to_local_error = false;
        if req.delete_pool && pool_opt.is_some() && !is_individual_sa_mode {
            if pool_blocked_by_upstream {
                pool_skipped_due_to_upstream = true;
            } else if local_delete_failed {
                pool_skipped_due_to_local_error = true;
            } else {
                report.pool_will_delete = true;
                report.unbound_drives = all_drives
                    .iter()
                    .filter(|d| d.pool_id == target_pid)
                    .map(|d| d.drive_name.clone())
                    .collect();
            }
        }

        let mut pool_delete_failed = false;
        if !req.dry_run && report.pool_will_delete {
            match self.db.delete_pool(target_pid).await {
                Ok(()) => report.pool_deleted = true,
                Err(e) => {
                    pool_delete_failed = true;
                    report.errors.push(format!("删除本地号池失败: {}", e));
                }
            }
        }

        let skipped_due_to_upstream = retained_blocked > 0 || pool_skipped_due_to_upstream;
        let stage_ok = !local_delete_failed && !pool_delete_failed && !skipped_due_to_upstream;
        let skip_note = if skipped_due_to_upstream {
            format!(
                "（因前置云端清理失败，已保留 {} 个本地 SA{}）",
                retained_blocked,
                if pool_skipped_due_to_upstream {
                    "并跳过删除该号池"
                } else {
                    ""
                }
            )
        } else if pool_skipped_due_to_local_error {
            "（因删除本地 SA 失败，已跳过删除该号池）".to_string()
        } else {
            String::new()
        };

        report.steps.push(SaProvisionStepLog {
            stage: "local_cleanup".into(),
            ok: stage_ok,
            message: if req.dry_run {
                format!(
                    "本地清理预览：待删本地 SA {} 个{}（已自动跳过被其他号池或网盘主账号引用的记录）{}",
                    report.local_sas_matched,
                    if report.pool_will_delete {
                        " + 删除该号池"
                    } else {
                        ""
                    },
                    skip_note
                )
            } else {
                format!(
                    "本地清理完成：已删本地 SA {} 个{}{}",
                    report.local_sas_deleted,
                    if report.pool_deleted {
                        " + 已删除该号池"
                    } else {
                        ""
                    },
                    skip_note
                )
            },
        });
        Ok(())
    }

    async fn cleanup_local_sa_accounts(
        &self,
        req: &SaCleanupReq,
        is_individual_sa_mode: bool,
        target_sa_accounts: &[GoogleAccount],
        snapshot: &LocalCleanupSnapshot<'_>,
        failure_tracker: &CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) -> (usize, bool) {
        let target_pid = req.pool_id.trim();
        let dry_run = req.dry_run;
        let other_pool_members: HashSet<String> = snapshot
            .all_pools
            .iter()
            .filter(|p| p.id != target_pid)
            .flat_map(|p| p.account_ids.iter().cloned())
            .collect();
        let primary_drive_accounts: HashSet<String> = snapshot
            .all_drives
            .iter()
            .flat_map(|d| {
                let mut ids = vec![d.account_id.clone()];
                if !d.watch_account_id.trim().is_empty() {
                    ids.push(d.watch_account_id.clone());
                }
                ids
            })
            .collect();

        let mut targets: HashSet<String> = HashSet::new();
        let mut items: Vec<LocalSaCleanupItem> = Vec::with_capacity(target_sa_accounts.len());
        let mut retained_blocked = 0usize;
        for acc in target_sa_accounts {
            // When cleaning a whole pool, skip SAs shared with OTHER pools.
            // When the user explicitly selected individual SA account_ids (no pool_id),
            // delete them and cascade-unlink from all pools via cleanup_delete_accounts_tx.
            let shared = !is_individual_sa_mode && other_pool_members.contains(&acc.id);
            let is_primary = primary_drive_accounts.contains(&acc.id);
            let blocked = failure_tracker.is_email_blocked(&acc.email);
            if !shared && !is_primary && blocked {
                retained_blocked += 1;
            }
            let will_delete = !shared && !is_primary && !blocked;
            if will_delete {
                report.local_sas_matched += 1;
                targets.insert(acc.id.clone());
            }
            items.push(LocalSaCleanupItem {
                account_id: acc.id.clone(),
                name: acc.name.clone(),
                email: acc.email.clone(),
                shared_with_other_pools: shared,
                used_as_drive_primary: is_primary,
                will_delete,
                deleted: false,
            });
        }

        let mut db_failed = false;
        if !dry_run && !targets.is_empty() {
            match self
                .db
                .cleanup_delete_accounts_tx(&targets, false, false, "")
                .await
            {
                Ok(outcome) => {
                    for target in &outcome.cleared_watches {
                        if target.watch.channel_id.is_empty() || target.watch.resource_id.is_empty()
                        {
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
                                    error = %err,
                                    "Best-effort remote watch channel teardown failed during SA cleanup"
                                );
                            }
                        }
                    }
                    let deleted_ids = outcome.deleted_accounts;
                    let deleted_set: HashSet<&str> =
                        deleted_ids.iter().map(String::as_str).collect();
                    for aid in &deleted_ids {
                        self.gdrive.invalidate_account_cache(aid);
                    }
                    report.local_sas_deleted += deleted_ids.len();
                    for item in &mut items {
                        if deleted_set.contains(item.account_id.as_str()) {
                            item.deleted = true;
                        }
                    }
                }
                Err(e) => {
                    db_failed = true;
                    report.errors.push(format!("批量删除本地 SA 失败: {}", e));
                }
            }
        }

        report.local_sas.extend(items);
        (retained_blocked, db_failed)
    }
}
