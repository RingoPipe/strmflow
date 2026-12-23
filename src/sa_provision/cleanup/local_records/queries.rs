use super::super::CleanupFailureTracker;
use crate::models::{AccountPool, DriveRecord, GoogleAccount, LocalSaCleanupItem, SaCleanupReq};
use crate::sa_provision::SaProvisionService;
use anyhow::Result;
use std::collections::HashSet;

pub(super) struct LocalCleanupSnapshot {
    pub(super) all_pools: Vec<AccountPool>,
    pub(super) all_drives: Vec<DriveRecord>,
}

pub(super) struct LocalSaDeletionPlan {
    pub(super) targets: HashSet<String>,
    pub(super) items: Vec<LocalSaCleanupItem>,
    pub(super) retained_blocked: usize,
}

pub(super) struct LocalSaCleanupOutcome {
    pub(super) retained_blocked: usize,
    pub(super) delete_failed: bool,
}

pub(super) struct PoolDeletionPlan {
    pub(super) will_delete: bool,
    pub(super) unbound_drives: Vec<String>,
    pub(super) skipped_due_to_upstream: bool,
    pub(super) skipped_due_to_local_error: bool,
}

impl SaProvisionService {
    pub(super) async fn load_local_cleanup_snapshot(&self) -> Result<LocalCleanupSnapshot> {
        let (all_pools, all_drives) = self
            .db
            .run_blocking(|db| Ok((db.list_pools()?, db.list_drives()?)))
            .await?;
        Ok(LocalCleanupSnapshot {
            all_pools,
            all_drives,
        })
    }
}

pub(super) fn plan_local_sa_deletions(
    target_pid: &str,
    is_individual_sa_mode: bool,
    target_sa_accounts: &[GoogleAccount],
    snapshot: &LocalCleanupSnapshot,
    failure_tracker: &CleanupFailureTracker,
) -> LocalSaDeletionPlan {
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

    LocalSaDeletionPlan {
        targets,
        items,
        retained_blocked,
    }
}

pub(super) fn plan_pool_deletion(
    req: &SaCleanupReq,
    pool_opt: Option<&AccountPool>,
    is_individual_sa_mode: bool,
    snapshot: &LocalCleanupSnapshot,
    failure_tracker: &CleanupFailureTracker,
    sa_outcome: &LocalSaCleanupOutcome,
) -> PoolDeletionPlan {
    let target_pid = req.pool_id.trim();
    let pool_blocked_by_upstream =
        failure_tracker.blocks_pool_deletion() || sa_outcome.retained_blocked > 0;
    let mut will_delete = false;
    let mut unbound_drives = Vec::new();
    let mut skipped_due_to_upstream = false;
    let mut skipped_due_to_local_error = false;

    if req.delete_pool && pool_opt.is_some() && !is_individual_sa_mode {
        if pool_blocked_by_upstream {
            skipped_due_to_upstream = true;
        } else if sa_outcome.delete_failed {
            skipped_due_to_local_error = true;
        } else {
            will_delete = true;
            unbound_drives = snapshot
                .all_drives
                .iter()
                .filter(|d| d.pool_id == target_pid)
                .map(|d| d.drive_name.clone())
                .collect();
        }
    }

    PoolDeletionPlan {
        will_delete,
        unbound_drives,
        skipped_due_to_upstream,
        skipped_due_to_local_error,
    }
}
