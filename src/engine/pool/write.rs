use super::super::SyncCoordinator;
use super::resolve::collect_ordered_pool_accounts;
use crate::models::*;

const MAX_POOL_COOLDOWN_BASE_SECS: u64 = 86_400;

impl SyncCoordinator {
    /// Checks whether `acc` is eligible for write operations on `drive_id`,
    /// combining `enabled`, `!read_only_lock`, and any cached Google Drive role probe.
    pub fn is_account_writable_for_drive(
        acc: &GoogleAccount,
        cached_role: Option<&AccountDriveRole>,
        require_trash_move: bool,
    ) -> bool {
        if !acc.enabled || acc.read_only_lock {
            return false;
        }
        if let Some(r) = cached_role {
            // Do not permanently block on transient probe network errors; block only definitive insufficient roles.
            if r.role != "error" {
                return if require_trash_move {
                    r.can_trash_move
                } else {
                    r.can_upload
                };
            }
        }
        true
    }

    /// Resolves writable accounts for a drive (for metadata upload or cloud dedupe).
    /// - If `explicit_pool_id` is non-empty, ONLY writable accounts in that pool are returned (no silent fallback).
    /// - Otherwise tries writable accounts in `drive.pool_id`, and falls back to `primary_acc` if writable.
    pub async fn resolve_drive_write_pool(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
        explicit_pool_id: Option<&str>,
        require_trash_move: bool,
    ) -> (Vec<GoogleAccount>, String, PoolScheduleStrategy, u64) {
        let drive_id = drive.drive_id.clone();
        let drive_pool_id = drive.pool_id.trim().to_string();
        let primary_acc_owned = primary_acc.clone();
        let explicit_pid = explicit_pool_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let explicit_pid_for_fallback = explicit_pid.clone();

        self.db
            .run_blocking(move |db| {
                let role_map = db
                    .list_account_drive_roles_for_drive(&drive_id)
                    .unwrap_or_default();

                let collect_pool = |pid: &str| -> Option<(
                    Vec<GoogleAccount>,
                    String,
                    PoolScheduleStrategy,
                    u64,
                )> {
                    let pool = db.get_pool(pid).ok()??;
                    let accts_map = db
                        .get_accounts_by_ids(&pool.account_ids)
                        .unwrap_or_default();
                    let accts = collect_ordered_pool_accounts(&pool.account_ids, accts_map, |a| {
                        Self::is_account_writable_for_drive(
                            a,
                            role_map.get(&a.id),
                            require_trash_move,
                        )
                    });
                    Some((
                        accts,
                        format!("write:{}", pool.id),
                        pool.strategy,
                        pool.cooldown_base_secs
                            .clamp(5, MAX_POOL_COOLDOWN_BASE_SECS),
                    ))
                };

                if let Some(pid) = explicit_pid.as_deref() {
                    if let Some(res) = collect_pool(pid) {
                        return Ok(res);
                    }
                    return Ok((
                        Vec::new(),
                        format!("write:{}", pid),
                        PoolScheduleStrategy::LeastInflight,
                        15,
                    ));
                }

                if !drive_pool_id.is_empty() {
                    if let Some((accts, key, strat, cd)) = collect_pool(&drive_pool_id) {
                        if !accts.is_empty() {
                            return Ok((accts, key, strat, cd));
                        }
                    }
                }

                if Self::is_account_writable_for_drive(
                    &primary_acc_owned,
                    role_map.get(&primary_acc_owned.id),
                    require_trash_move,
                ) {
                    Ok((
                        vec![primary_acc_owned],
                        format!("write:drive:{}", drive_id),
                        PoolScheduleStrategy::Failover,
                        15,
                    ))
                } else {
                    Ok((
                        Vec::new(),
                        format!("write:drive:{}", drive_id),
                        PoolScheduleStrategy::Failover,
                        15,
                    ))
                }
            })
            .await
            .unwrap_or_else(|err| {
                tracing::warn!(
                    drive_id = %drive.drive_id,
                    error = %err,
                    "Failed to resolve drive write pool from DB; returning empty write pool"
                );
                let fallback_key = explicit_pid_for_fallback
                    .map(|pid| format!("write:{}", pid))
                    .unwrap_or_else(|| format!("write:drive:{}", drive.drive_id));
                (Vec::new(), fallback_key, PoolScheduleStrategy::Failover, 15)
            })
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
        let db = Database::open(&dir.path().join("pool_write.db")).expect("open db");
        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).expect("hub"),
            IntegrationDispatcher::new().expect("dispatcher"),
        )
        .with_disk_logging_disabled();
        (dir, coord)
    }

    fn make_account(id: &str, enabled: bool, read_only_lock: bool) -> GoogleAccount {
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
            read_only_lock,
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
            drive_name: "WriteDrive".to_string(),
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

    fn make_role(
        account_id: &str,
        drive_id: &str,
        role: &str,
        can_upload: bool,
        can_trash_move: bool,
    ) -> AccountDriveRole {
        AccountDriveRole {
            account_id: account_id.to_string(),
            drive_id: drive_id.to_string(),
            role: role.to_string(),
            can_read: true,
            can_upload,
            can_trash_move,
            error: String::new(),
            checked_at: Utc::now(),
        }
    }

    #[test]
    fn test_is_account_writable_for_drive_matrix() {
        let disabled = make_account("a", false, false);
        let locked = make_account("b", true, true);
        let ok_acc = make_account("c", true, false);

        assert!(!SyncCoordinator::is_account_writable_for_drive(
            &disabled, None, false
        ));
        assert!(!SyncCoordinator::is_account_writable_for_drive(
            &locked, None, false
        ));
        assert!(SyncCoordinator::is_account_writable_for_drive(
            &ok_acc, None, false
        ));
        assert!(SyncCoordinator::is_account_writable_for_drive(
            &ok_acc, None, true
        ));

        // Transient probe errors do not permanently block writes.
        let err_role = make_role("c", "drv-1", "error", false, false);
        assert!(SyncCoordinator::is_account_writable_for_drive(
            &ok_acc,
            Some(&err_role),
            false
        ));
        assert!(SyncCoordinator::is_account_writable_for_drive(
            &ok_acc,
            Some(&err_role),
            true
        ));

        // Contributor can upload but cannot trash/move.
        let contributor = make_role("c", "drv-1", "contributor", true, false);
        assert!(SyncCoordinator::is_account_writable_for_drive(
            &ok_acc,
            Some(&contributor),
            false
        ));
        assert!(!SyncCoordinator::is_account_writable_for_drive(
            &ok_acc,
            Some(&contributor),
            true
        ));

        // Content manager can both upload and trash/move.
        let manager = make_role("c", "drv-1", "content_manager", true, true);
        assert!(SyncCoordinator::is_account_writable_for_drive(
            &ok_acc,
            Some(&manager),
            true
        ));

        // Viewer cannot upload or trash/move.
        let viewer = make_role("c", "drv-1", "viewer", false, false);
        assert!(!SyncCoordinator::is_account_writable_for_drive(
            &ok_acc,
            Some(&viewer),
            false
        ));
    }

    #[tokio::test]
    async fn test_resolve_drive_write_pool_explicit_pool_never_silently_falls_back() {
        let (_dir, coord) = make_coord();
        let primary = make_account("primary", true, false);
        let drive = make_drive("drv-w1", "pool-drive");

        coord
            .db
            .upsert_account(&make_account("ro-acc", true, true))
            .await
            .unwrap();
        coord
            .db
            .upsert_account(&make_account("contrib-acc", true, false))
            .await
            .unwrap();
        coord
            .db
            .upsert_account(&make_account("mgr-acc", true, false))
            .await
            .unwrap();
        coord
            .db
            .upsert_account_drive_role(&make_role(
                "contrib-acc",
                "drv-w1",
                "contributor",
                true,
                false,
            ))
            .await
            .unwrap();
        coord
            .db
            .upsert_account_drive_role(&make_role(
                "mgr-acc",
                "drv-w1",
                "content_manager",
                true,
                true,
            ))
            .await
            .unwrap();

        coord
            .db
            .upsert_pool(&AccountPool {
                id: "pool-explicit".to_string(),
                name: "Explicit Write".to_string(),
                description: String::new(),
                account_ids: vec![
                    "ro-acc".to_string(),
                    "contrib-acc".to_string(),
                    "mgr-acc".to_string(),
                ],
                strategy: PoolScheduleStrategy::RoundRobin,
                max_concurrency: 4,
                cooldown_base_secs: 2,
                created_at: Utc::now(),
            })
            .await
            .unwrap();

        // Upload mode returns contributor and manager, with cooldown floored at 5s.
        let (accts, key, strat, cd) = coord
            .resolve_drive_write_pool(&drive, &primary, Some(" pool-explicit "), false)
            .await;
        let ids: Vec<&str> = accts.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, vec!["contrib-acc", "mgr-acc"]);
        assert_eq!(key, "write:pool-explicit");
        assert_eq!(strat, PoolScheduleStrategy::RoundRobin);
        assert_eq!(cd, 5);

        // Trash/move mode filters out contributor.
        let (accts, _, _, _) = coord
            .resolve_drive_write_pool(&drive, &primary, Some("pool-explicit"), true)
            .await;
        let ids: Vec<&str> = accts.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, vec!["mgr-acc"]);

        // Explicit pool with only read-only accounts returns empty without falling back to primary.
        coord
            .db
            .upsert_pool(&AccountPool {
                id: "pool-ro".to_string(),
                name: "Read Only".to_string(),
                description: String::new(),
                account_ids: vec!["ro-acc".to_string()],
                strategy: PoolScheduleStrategy::Failover,
                max_concurrency: 2,
                cooldown_base_secs: 10,
                created_at: Utc::now(),
            })
            .await
            .unwrap();
        let (accts, key, strat, cd) = coord
            .resolve_drive_write_pool(&drive, &primary, Some("pool-ro"), false)
            .await;
        assert!(accts.is_empty());
        assert_eq!(key, "write:pool-ro");
        assert_eq!(strat, PoolScheduleStrategy::Failover);
        assert_eq!(cd, 10);

        // Missing explicit pool returns empty with LeastInflight and 15s cooldown.
        let (accts, key, strat, cd) = coord
            .resolve_drive_write_pool(&drive, &primary, Some("pool-nonexistent"), false)
            .await;
        assert!(accts.is_empty());
        assert_eq!(key, "write:pool-nonexistent");
        assert_eq!(strat, PoolScheduleStrategy::LeastInflight);
        assert_eq!(cd, 15);
    }

    #[tokio::test]
    async fn test_resolve_drive_write_pool_drive_pool_and_primary_fallback() {
        let (_dir, coord) = make_coord();
        let primary_ok = make_account("primary", true, false);
        let primary_ro = make_account("primary-ro", true, true);

        coord
            .db
            .upsert_account(&make_account("ro-acc", true, true))
            .await
            .unwrap();
        coord
            .db
            .upsert_account(&make_account("writer-acc", true, false))
            .await
            .unwrap();

        coord
            .db
            .upsert_pool(&AccountPool {
                id: "pool-rw".to_string(),
                name: "RW Pool".to_string(),
                description: String::new(),
                account_ids: vec!["ro-acc".to_string(), "writer-acc".to_string()],
                strategy: PoolScheduleStrategy::LeastInflight,
                max_concurrency: 4,
                cooldown_base_secs: 20,
                created_at: Utc::now(),
            })
            .await
            .unwrap();
        coord
            .db
            .upsert_pool(&AccountPool {
                id: "pool-empty-writable".to_string(),
                name: "No Writable".to_string(),
                description: String::new(),
                account_ids: vec!["ro-acc".to_string()],
                strategy: PoolScheduleStrategy::RoundRobin,
                max_concurrency: 4,
                cooldown_base_secs: 20,
                created_at: Utc::now(),
            })
            .await
            .unwrap();

        // Whitespace explicit_pool_id is treated as None and uses drive.pool_id.
        let drive_rw = make_drive("drv-rw", "pool-rw");
        let (accts, key, strat, cd) = coord
            .resolve_drive_write_pool(&drive_rw, &primary_ok, Some("   "), false)
            .await;
        assert_eq!(accts.len(), 1);
        assert_eq!(accts[0].id, "writer-acc");
        assert_eq!(key, "write:pool-rw");
        assert_eq!(strat, PoolScheduleStrategy::LeastInflight);
        assert_eq!(cd, 20);

        // Drive pool with no writable accounts falls back to writable primary account.
        let drive_fallback = make_drive("drv-fb", "pool-empty-writable");
        let (accts, key, strat, cd) = coord
            .resolve_drive_write_pool(&drive_fallback, &primary_ok, None, false)
            .await;
        assert_eq!(accts.len(), 1);
        assert_eq!(accts[0].id, "primary");
        assert_eq!(key, "write:drive:drv-fb");
        assert_eq!(strat, PoolScheduleStrategy::Failover);
        assert_eq!(cd, 15);

        // When primary is also read-only locked, returns empty.
        let (accts, key, strat, cd) = coord
            .resolve_drive_write_pool(&drive_fallback, &primary_ro, None, false)
            .await;
        assert!(accts.is_empty());
        assert_eq!(key, "write:drive:drv-fb");
        assert_eq!(strat, PoolScheduleStrategy::Failover);
        assert_eq!(cd, 15);
    }
}
