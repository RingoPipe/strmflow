use super::super::SyncCoordinator;
use crate::models::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Clone)]
pub(in crate::engine) struct ResolvedReadPool {
    pub(in crate::engine) accounts: Arc<Vec<GoogleAccount>>,
    pub(in crate::engine) pool_key: String,
    pub(in crate::engine) strategy: PoolScheduleStrategy,
    pub(in crate::engine) cooldown_base_secs: u64,
}

pub(super) fn collect_ordered_pool_accounts(
    account_ids: &[String],
    mut accts_map: HashMap<String, GoogleAccount>,
    mut predicate: impl FnMut(&GoogleAccount) -> bool,
) -> Vec<GoogleAccount> {
    let mut accts = Vec::with_capacity(accts_map.len());
    let mut seen = HashSet::with_capacity(account_ids.len());
    for aid in account_ids {
        if seen.insert(aid.as_str()) {
            if let Some(a) = accts_map.remove(aid) {
                if predicate(&a) {
                    accts.push(a);
                }
            }
        }
    }
    accts
}

impl SyncCoordinator {
    /// Resolves the active read account pool for a drive (falls back to `[primary_acc]`).
    pub async fn resolve_drive_read_pool(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
    ) -> (Vec<GoogleAccount>, String, PoolScheduleStrategy, usize, u64) {
        let pool_id = drive.pool_id.trim().to_string();
        if !pool_id.is_empty() {
            if let Ok(Some(resolved)) = self
                .db
                .run_blocking(move |db| {
                    let Some(pool) = db.get_pool(&pool_id)? else {
                        return Ok(None);
                    };
                    let accts_map = db
                        .get_accounts_by_ids(&pool.account_ids)
                        .unwrap_or_default();
                    let accts =
                        collect_ordered_pool_accounts(&pool.account_ids, accts_map, |a| a.enabled);
                    if accts.is_empty() {
                        Ok(None)
                    } else {
                        Ok(Some((
                            accts,
                            pool.id,
                            pool.strategy,
                            pool.max_concurrency.clamp(1, 16),
                            pool.cooldown_base_secs.max(5),
                        )))
                    }
                })
                .await
            {
                return resolved;
            }
        }
        (
            vec![primary_acc.clone()],
            format!("drive:{}", drive.drive_id),
            PoolScheduleStrategy::Failover,
            1,
            15,
        )
    }

    pub(in crate::engine) async fn resolve_drive_read_pool_cached(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
    ) -> ResolvedReadPool {
        let (accts, pool_key, strategy, _max_concurrency, cooldown_base_secs) =
            self.resolve_drive_read_pool(drive, primary_acc).await;
        ResolvedReadPool {
            accounts: Arc::new(accts),
            pool_key,
            strategy,
            cooldown_base_secs,
        }
    }
}
