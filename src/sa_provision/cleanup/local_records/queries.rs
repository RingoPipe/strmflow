use super::super::CleanupFailureTracker;
use super::LocalCleanupInput;
use crate::models::{AccountPool, DriveRecord, GoogleAccount, LocalSaCleanupItem};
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
    let other_pool_members: HashSet<&str> = snapshot
        .all_pools
        .iter()
        .filter(|p| p.id != target_pid)
        .flat_map(|p| p.account_ids.iter().map(String::as_str))
        .collect();
    let primary_drive_accounts: HashSet<&str> = snapshot
        .all_drives
        .iter()
        .flat_map(|d| {
            let watch =
                (!d.watch_account_id.trim().is_empty()).then_some(d.watch_account_id.as_str());
            std::iter::once(d.account_id.as_str()).chain(watch)
        })
        .collect();

    let mut targets: HashSet<String> = HashSet::new();
    let mut items: Vec<LocalSaCleanupItem> = Vec::with_capacity(target_sa_accounts.len());
    let mut retained_blocked = 0usize;
    for acc in target_sa_accounts {
        // When cleaning a whole pool, skip SAs shared with OTHER pools.
        // When the user explicitly selected individual SA account_ids (no pool_id),
        // delete them and cascade-unlink from all pools via cleanup_delete_accounts_tx.
        let shared = !is_individual_sa_mode && other_pool_members.contains(acc.id.as_str());
        let is_primary = primary_drive_accounts.contains(acc.id.as_str());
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
    input: &LocalCleanupInput<'_>,
    snapshot: &LocalCleanupSnapshot,
    sa_outcome: &LocalSaCleanupOutcome,
) -> PoolDeletionPlan {
    let target_pid = input.req.pool_id.trim();
    let pool_blocked_by_upstream =
        input.failure_tracker.blocks_pool_deletion() || sa_outcome.retained_blocked > 0;
    let mut will_delete = false;
    let mut unbound_drives = Vec::new();
    let mut skipped_due_to_upstream = false;
    let mut skipped_due_to_local_error = false;

    if input.req.delete_pool && input.pool_opt.is_some() && !input.is_individual_sa_mode {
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

#[cfg(test)]
mod tests {
    use super::{
        plan_local_sa_deletions, plan_pool_deletion, LocalCleanupSnapshot, LocalSaCleanupOutcome,
    };
    use crate::models::{
        AccountPool, DriveRecord, GoogleAccount, GoogleAuthType, PoolScheduleStrategy, SaCleanupReq,
    };
    use crate::sa_provision::cleanup::context::CleanupFailureTracker;
    use chrono::Utc;

    fn sample_sa(id: &str, email: &str) -> GoogleAccount {
        GoogleAccount {
            id: id.into(),
            name: id.into(),
            email: email.into(),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: "proj-1".into(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            created_at: Utc::now(),
        }
    }

    fn sample_pool(id: &str, accounts: Vec<&str>) -> AccountPool {
        AccountPool {
            id: id.into(),
            name: id.into(),
            description: String::new(),
            account_ids: accounts.into_iter().map(str::to_string).collect(),
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 4,
            cooldown_base_secs: 15,
            created_at: Utc::now(),
        }
    }

    fn sample_drive(
        id: &str,
        name: &str,
        account_id: &str,
        watch_id: &str,
        pool_id: &str,
    ) -> DriveRecord {
        DriveRecord {
            drive_id: id.into(),
            account_id: account_id.into(),
            watch_account_id: watch_id.into(),
            pool_id: pool_id.into(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: name.into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: crate::models::CloudProviderType::GoogleDrive,
            provider_config_json: "{}".to_string(),
        }
    }

    #[test]
    fn test_plan_local_sa_deletions_respects_sharing_drive_bindings_and_upstream_blocks() {
        let snapshot = LocalCleanupSnapshot {
            all_pools: vec![
                sample_pool(
                    "pool-1",
                    vec!["sa-ok", "sa-shared", "sa-prim", "sa-watch", "sa-blocked"],
                ),
                sample_pool("pool-2", vec!["sa-shared"]),
            ],
            all_drives: vec![sample_drive(
                "drv-1", "Drive 1", "sa-prim", "sa-watch", "pool-1",
            )],
        };
        let sas = vec![
            sample_sa("sa-ok", "ok@demo.iam.gserviceaccount.com"),
            sample_sa("sa-shared", "shared@demo.iam.gserviceaccount.com"),
            sample_sa("sa-prim", "prim@demo.iam.gserviceaccount.com"),
            sample_sa("sa-watch", "watch@demo.iam.gserviceaccount.com"),
            sample_sa("sa-blocked", "blocked@demo.iam.gserviceaccount.com"),
        ];
        let mut tracker = CleanupFailureTracker::default();
        tracker.block_email("blocked@demo.iam.gserviceaccount.com");
        tracker.block_email("shared@demo.iam.gserviceaccount.com");

        let pool_plan = plan_local_sa_deletions("pool-1", false, &sas, &snapshot, &tracker);
        assert_eq!(pool_plan.targets.len(), 1);
        assert!(pool_plan.targets.contains("sa-ok"));
        assert_eq!(pool_plan.retained_blocked, 1);

        let indiv_plan = plan_local_sa_deletions(
            "",
            true,
            &[sample_sa(
                "sa-shared",
                "shared@demo.iam.gserviceaccount.com",
            )],
            &snapshot,
            &CleanupFailureTracker::default(),
        );
        assert!(indiv_plan.targets.contains("sa-shared"));
        assert!(!indiv_plan.items[0].shared_with_other_pools);
        assert!(indiv_plan.items[0].will_delete);
    }

    #[test]
    fn test_plan_pool_deletion_handles_gating_and_unbound_drives() {
        let pool = sample_pool("pool-1", vec!["sa-1"]);
        let snapshot = LocalCleanupSnapshot {
            all_pools: vec![pool.clone()],
            all_drives: vec![
                sample_drive("drv-1", "Movies", "admin", "", "pool-1"),
                sample_drive("drv-2", "Shows", "admin", "", "pool-2"),
            ],
        };
        let mut req: SaCleanupReq = serde_json::from_str("{}").unwrap();
        req.pool_id = " pool-1 ".into();
        req.delete_pool = true;

        let ok_outcome = LocalSaCleanupOutcome {
            retained_blocked: 0,
            delete_failed: false,
        };
        let default_tracker = CleanupFailureTracker::default();
        let clean = plan_pool_deletion(
            &super::LocalCleanupInput {
                req: &req,
                pool_opt: Some(&pool),
                is_individual_sa_mode: false,
                target_sa_accounts: &[],
                failure_tracker: &default_tracker,
            },
            &snapshot,
            &ok_outcome,
        );
        assert!(clean.will_delete);
        assert_eq!(clean.unbound_drives, vec!["Movies".to_string()]);
        assert!(!clean.skipped_due_to_upstream);
        assert!(!clean.skipped_due_to_local_error);

        let mut upstream_tracker = CleanupFailureTracker::default();
        upstream_tracker.block_pool();
        let blocked_up = plan_pool_deletion(
            &super::LocalCleanupInput {
                req: &req,
                pool_opt: Some(&pool),
                is_individual_sa_mode: false,
                target_sa_accounts: &[],
                failure_tracker: &upstream_tracker,
            },
            &snapshot,
            &ok_outcome,
        );
        assert!(!blocked_up.will_delete);
        assert!(blocked_up.skipped_due_to_upstream);

        let failed_local = plan_pool_deletion(
            &super::LocalCleanupInput {
                req: &req,
                pool_opt: Some(&pool),
                is_individual_sa_mode: false,
                target_sa_accounts: &[],
                failure_tracker: &default_tracker,
            },
            &snapshot,
            &LocalSaCleanupOutcome {
                retained_blocked: 0,
                delete_failed: true,
            },
        );
        assert!(!failed_local.will_delete);
        assert!(failed_local.skipped_due_to_local_error);

        let indiv = plan_pool_deletion(
            &super::LocalCleanupInput {
                req: &req,
                pool_opt: Some(&pool),
                is_individual_sa_mode: true,
                target_sa_accounts: &[],
                failure_tracker: &default_tracker,
            },
            &snapshot,
            &ok_outcome,
        );
        assert!(!indiv.will_delete);
    }
}
