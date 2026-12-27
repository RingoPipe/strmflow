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

const MAX_POOL_COOLDOWN_BASE_SECS: u64 = 86_400;

impl SyncCoordinator {
    /// Resolves the active read account pool for a drive (falls back to `[primary_acc]`).
    pub async fn resolve_drive_read_pool(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
    ) -> (Vec<GoogleAccount>, String, PoolScheduleStrategy, usize, u64) {
        let pool_id_trimmed = drive.pool_id.trim();
        if !pool_id_trimmed.is_empty() {
            let pool_id = pool_id_trimmed.to_string();
            match self
                .db
                .run_blocking(move |db| {
                    let Some(pool) = db.get_pool(&pool_id)? else {
                        return Ok(None);
                    };
                    let accts_map = db.get_accounts_by_ids(&pool.account_ids)?;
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
                            pool.cooldown_base_secs
                                .clamp(5, MAX_POOL_COOLDOWN_BASE_SECS),
                        )))
                    }
                })
                .await
            {
                Ok(Some(resolved)) => return resolved,
                Ok(None) => {}
                Err(err) => {
                    tracing::warn!(
                        drive_id = %drive.drive_id,
                        pool_id = %pool_id_trimmed,
                        error = %err,
                        "Failed to resolve drive read pool from DB; falling back to primary account"
                    );
                }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use chrono::Utc;
    use tempfile::TempDir;

    fn make_coord() -> (TempDir, SyncCoordinator) {
        let dir = TempDir::new().expect("temp dir");
        let db = Database::open(&dir.path().join("pool_resolve.db")).expect("open db");
        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).expect("hub"),
            IntegrationDispatcher::new().expect("dispatcher"),
        )
        .with_disk_logging_disabled();
        (dir, coord)
    }

    fn make_account(id: &str, enabled: bool) -> GoogleAccount {
        GoogleAccount {
            id: id.to_string(),
            name: format!("Account {id}"),
            email: format!("{id}@example.com"),
            auth_type: GoogleAuthType::OAuth,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            qps_limit: None,
            enabled,
            read_only_lock: false,
            oauth_scopes: String::new(),
            created_at: Utc::now(),
        }
    }

    fn make_drive(drive_id: &str, pool_id: &str) -> DriveRecord {
        DriveRecord {
            drive_id: drive_id.to_string(),
            account_id: "primary".to_string(),
            watch_account_id: String::new(),
            pool_id: pool_id.to_string(),
            drive_name: "TestDrive".to_string(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".to_string(),
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            pull_concurrency_mode: "auto".to_string(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        }
    }

    #[test]
    fn test_collect_ordered_pool_accounts_preserves_order_deduplicates_and_filters() {
        let mut map = HashMap::new();
        map.insert("a1".to_string(), make_account("a1", true));
        map.insert("a2".to_string(), make_account("a2", false));
        map.insert("a3".to_string(), make_account("a3", true));

        let ids = vec![
            "a3".to_string(),
            "missing".to_string(),
            "a2".to_string(),
            "a3".to_string(),
            "a1".to_string(),
            "a1".to_string(),
        ];
        let collected = collect_ordered_pool_accounts(&ids, map, |a| a.enabled);
        let collected_ids: Vec<&str> = collected.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(collected_ids, vec!["a3", "a1"]);
    }

    #[tokio::test]
    async fn test_resolve_drive_read_pool_fallback_cases() {
        let (_dir, coord) = make_coord();
        let primary = make_account("primary", true);

        // Blank or whitespace pool_id falls back to the primary account.
        let drive_blank = make_drive("drv-1", "   ");
        let (accts, key, strat, conc, cd) =
            coord.resolve_drive_read_pool(&drive_blank, &primary).await;
        assert_eq!(accts.len(), 1);
        assert_eq!(accts[0].id, "primary");
        assert_eq!(key, "drive:drv-1");
        assert_eq!(strat, PoolScheduleStrategy::Failover);
        assert_eq!(conc, 1);
        assert_eq!(cd, 15);

        // Nonexistent pool falls back to primary.
        let drive_missing = make_drive("drv-2", "pool-missing");
        let (accts, key, strat, conc, cd) = coord
            .resolve_drive_read_pool(&drive_missing, &primary)
            .await;
        assert_eq!(accts.len(), 1);
        assert_eq!(accts[0].id, "primary");
        assert_eq!(key, "drive:drv-2");
        assert_eq!(strat, PoolScheduleStrategy::Failover);
        assert_eq!(conc, 1);
        assert_eq!(cd, 15);

        // Pool whose accounts are all disabled falls back to primary.
        coord
            .db
            .upsert_account(&make_account("dis-1", false))
            .await
            .unwrap();
        coord
            .db
            .upsert_pool(&AccountPool {
                id: "pool-disabled".to_string(),
                name: "Disabled Pool".to_string(),
                description: String::new(),
                account_ids: vec!["dis-1".to_string()],
                strategy: PoolScheduleStrategy::RoundRobin,
                max_concurrency: 4,
                cooldown_base_secs: 20,
                created_at: Utc::now(),
            })
            .await
            .unwrap();
        let drive_disabled_pool = make_drive("drv-3", "pool-disabled");
        let (accts, key, strat, conc, cd) = coord
            .resolve_drive_read_pool(&drive_disabled_pool, &primary)
            .await;
        assert_eq!(accts.len(), 1);
        assert_eq!(accts[0].id, "primary");
        assert_eq!(key, "drive:drv-3");
        assert_eq!(strat, PoolScheduleStrategy::Failover);
        assert_eq!(conc, 1);
        assert_eq!(cd, 15);
    }

    #[tokio::test]
    async fn test_resolve_drive_read_pool_ordering_clamping_and_cached_wrapper() {
        let (_dir, coord) = make_coord();
        let primary = make_account("primary", true);

        coord
            .db
            .upsert_account(&make_account("acc-a", true))
            .await
            .unwrap();
        coord
            .db
            .upsert_account(&make_account("acc-b", false))
            .await
            .unwrap();
        coord
            .db
            .upsert_account(&make_account("acc-c", true))
            .await
            .unwrap();

        // Low bounds clamp max_concurrency to 1 and cooldown_base_secs to 5.
        coord
            .db
            .upsert_pool(&AccountPool {
                id: "pool-low".to_string(),
                name: "Low Bounds".to_string(),
                description: String::new(),
                account_ids: vec![
                    "acc-c".to_string(),
                    "acc-b".to_string(),
                    "acc-c".to_string(),
                    "acc-a".to_string(),
                ],
                strategy: PoolScheduleStrategy::RoundRobin,
                max_concurrency: 0,
                cooldown_base_secs: 1,
                created_at: Utc::now(),
            })
            .await
            .unwrap();

        let drive_low = make_drive("drv-low", " pool-low ");
        let (accts, key, strat, conc, cd) =
            coord.resolve_drive_read_pool(&drive_low, &primary).await;
        let ids: Vec<&str> = accts.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, vec!["acc-c", "acc-a"]);
        assert_eq!(key, "pool-low");
        assert_eq!(strat, PoolScheduleStrategy::RoundRobin);
        assert_eq!(conc, 1);
        assert_eq!(cd, 5);

        let cached = coord
            .resolve_drive_read_pool_cached(&drive_low, &primary)
            .await;
        assert_eq!(cached.pool_key, "pool-low");
        assert_eq!(cached.strategy, PoolScheduleStrategy::RoundRobin);
        assert_eq!(cached.cooldown_base_secs, 5);
        assert_eq!(cached.accounts.len(), 2);

        // Upper bound clamps max_concurrency to 16 and cooldown_base_secs to 86400.
        coord
            .db
            .upsert_pool(&AccountPool {
                id: "pool-high".to_string(),
                name: "High Bounds".to_string(),
                description: String::new(),
                account_ids: vec!["acc-a".to_string()],
                strategy: PoolScheduleStrategy::LeastInflight,
                max_concurrency: 64,
                cooldown_base_secs: u64::MAX,
                created_at: Utc::now(),
            })
            .await
            .unwrap();
        let drive_high = make_drive("drv-high", "pool-high");
        let (_, _, strat, conc, cd) = coord.resolve_drive_read_pool(&drive_high, &primary).await;
        assert_eq!(strat, PoolScheduleStrategy::LeastInflight);
        assert_eq!(conc, 16);
        assert_eq!(cd, MAX_POOL_COOLDOWN_BASE_SECS);
    }
}
