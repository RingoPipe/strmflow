use super::types::{AuditLookupMaps, AuditPlan};
use crate::api::services::{internal_service_err, ServiceError};
use crate::engine::SyncCoordinator;
use crate::models::*;
use std::collections::{HashMap, HashSet};

fn build_audit_lookup_maps(
    all_pools: &[AccountPool],
    all_drives: &[DriveRecord],
    all_roles: Vec<AccountDriveRole>,
) -> AuditLookupMaps {
    let shared_drive_ids: HashSet<String> = all_drives
        .iter()
        .filter(|d| d.is_team_drive)
        .map(|d| d.drive_id.clone())
        .collect();

    let mut pools_by_acc: HashMap<String, Vec<String>> = HashMap::new();
    for p in all_pools {
        for aid in &p.account_ids {
            pools_by_acc
                .entry(aid.clone())
                .or_default()
                .push(p.name.clone());
        }
    }

    let mut bound_by_acc: HashMap<String, (Vec<String>, bool)> = HashMap::new();
    for d in all_drives {
        if !d.account_id.trim().is_empty() {
            let entry = bound_by_acc.entry(d.account_id.clone()).or_default();
            entry.0.push(format!("{} (主账号)", d.drive_name));
            entry.1 = true;
        }
        if !d.watch_account_id.trim().is_empty() {
            let entry = bound_by_acc.entry(d.watch_account_id.clone()).or_default();
            entry.0.push(format!("{} (Watch)", d.drive_name));
        }
    }

    let mut roles_by_acc: HashMap<String, Vec<AccountDriveRole>> = HashMap::new();
    for r in all_roles {
        if shared_drive_ids.contains(&r.drive_id) {
            roles_by_acc
                .entry(r.account_id.clone())
                .or_default()
                .push(r);
        }
    }

    AuditLookupMaps {
        shared_drive_ids,
        pools_by_acc,
        bound_by_acc,
        roles_by_acc,
    }
}

pub(super) async fn load_audit_plan(
    coord: &SyncCoordinator,
    pool_id: &str,
) -> Result<AuditPlan, ServiceError> {
    let (all_accounts, all_pools, all_drives, all_roles) = coord
        .db
        .run_blocking(|db| {
            let all_accounts = db.list_accounts()?;
            let all_pools = db.list_pools()?;
            let all_drives = db.list_drives()?;
            let all_roles = db.list_account_drive_roles()?;
            Ok((all_accounts, all_pools, all_drives, all_roles))
        })
        .await
        .map_err(internal_service_err)?;

    let acc_by_id: HashMap<&str, &GoogleAccount> =
        all_accounts.iter().map(|a| (a.id.as_str(), a)).collect();

    let pool_id_trim = pool_id.trim().to_string();
    let mut dangling_seen: HashSet<&str> = HashSet::new();
    let mut dangling_account_ids: Vec<String> = Vec::new();
    let mut pool_name = String::new();
    let targets: Vec<GoogleAccount> = if !pool_id_trim.is_empty() {
        let pool = all_pools
            .iter()
            .find(|p| p.id == pool_id_trim)
            .ok_or_else(|| ServiceError::NotFound("号池不存在".to_string()))?;
        pool_name = pool.name.clone();
        let mut list = Vec::new();
        for aid in &pool.account_ids {
            if let Some(a) = acc_by_id.get(aid.as_str()) {
                list.push((*a).clone());
            } else if dangling_seen.insert(aid.as_str()) {
                dangling_account_ids.push(aid.clone());
            }
        }
        list
    } else {
        for p in &all_pools {
            for aid in &p.account_ids {
                if !acc_by_id.contains_key(aid.as_str()) && dangling_seen.insert(aid.as_str()) {
                    dangling_account_ids.push(aid.clone());
                }
            }
        }
        all_accounts.clone()
    };

    let maps = build_audit_lookup_maps(&all_pools, &all_drives, all_roles);
    Ok(AuditPlan {
        pool_id: pool_id_trim,
        pool_name,
        targets,
        dangling_account_ids,
        maps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use chrono::Utc;

    fn sample_drive(
        id: &str,
        name: &str,
        account_id: &str,
        watch_account_id: &str,
        is_team_drive: bool,
    ) -> DriveRecord {
        DriveRecord {
            drive_id: id.into(),
            account_id: account_id.into(),
            watch_account_id: watch_account_id.into(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: name.into(),
            remark: String::new(),
            is_team_drive,
            start_page_token: String::new(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: CloudProviderType::GoogleDrive,
            provider_config_json: "{}".into(),
        }
    }

    fn sample_account(id: &str) -> GoogleAccount {
        GoogleAccount {
            id: id.into(),
            name: format!("Acc {}", id),
            email: format!("{}@example.com", id),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn build_audit_lookup_maps_indexes_pools_bindings_and_shared_drive_roles() {
        let pools = vec![
            AccountPool {
                id: "p1".into(),
                name: "Pool A".into(),
                description: String::new(),
                account_ids: vec!["a1".into(), "a2".into()],
                strategy: PoolScheduleStrategy::RoundRobin,
                max_concurrency: 4,
                cooldown_base_secs: 60,
                created_at: Utc::now(),
            },
            AccountPool {
                id: "p2".into(),
                name: "Pool B".into(),
                description: String::new(),
                account_ids: vec!["a1".into()],
                strategy: PoolScheduleStrategy::RoundRobin,
                max_concurrency: 4,
                cooldown_base_secs: 60,
                created_at: Utc::now(),
            },
        ];
        let drives = vec![
            sample_drive("td-1", "Movies", "a1", "a2", true),
            sample_drive("my-1", "Personal", " ", "", false),
        ];
        let roles = vec![
            AccountDriveRole {
                account_id: "a1".into(),
                drive_id: "td-1".into(),
                role: "viewer".into(),
                can_read: true,
                can_upload: false,
                can_trash_move: false,
                error: String::new(),
                checked_at: Utc::now(),
            },
            AccountDriveRole {
                account_id: "a1".into(),
                drive_id: "my-1".into(),
                role: "manager".into(),
                can_read: true,
                can_upload: true,
                can_trash_move: true,
                error: String::new(),
                checked_at: Utc::now(),
            },
        ];

        let maps = build_audit_lookup_maps(&pools, &drives, roles);
        assert_eq!(maps.shared_drive_ids.len(), 1);
        assert!(maps.shared_drive_ids.contains("td-1"));
        assert_eq!(maps.pools_by_acc["a1"], vec!["Pool A", "Pool B"]);
        assert_eq!(maps.pools_by_acc["a2"], vec!["Pool A"]);

        let (a1_bounds, a1_primary) = &maps.bound_by_acc["a1"];
        assert!(a1_primary);
        assert_eq!(a1_bounds, &vec!["Movies (主账号)".to_string()]);

        let (a2_bounds, a2_primary) = &maps.bound_by_acc["a2"];
        assert!(!a2_primary);
        assert_eq!(a2_bounds, &vec!["Movies (Watch)".to_string()]);

        assert_eq!(maps.roles_by_acc["a1"].len(), 1);
        assert_eq!(maps.roles_by_acc["a1"][0].drive_id, "td-1");
    }

    #[tokio::test]
    async fn load_audit_plan_handles_missing_pool_and_dangling_account_ids() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("audit_plan.db")).unwrap();
        let acc = sample_account("acc-live");
        db.upsert_account(&acc).await.unwrap();
        db.upsert_pool(&AccountPool {
            id: "pool-1".into(),
            name: "Main Pool".into(),
            description: String::new(),
            account_ids: vec!["acc-live".into(), "acc-ghost".into()],
            strategy: PoolScheduleStrategy::RoundRobin,
            max_concurrency: 4,
            cooldown_base_secs: 60,
            created_at: Utc::now(),
        })
        .await
        .unwrap();
        db.upsert_pool(&AccountPool {
            id: "pool-2".into(),
            name: "Second Pool".into(),
            description: String::new(),
            account_ids: vec!["acc-ghost".into()],
            strategy: PoolScheduleStrategy::RoundRobin,
            max_concurrency: 4,
            cooldown_base_secs: 60,
            created_at: Utc::now(),
        })
        .await
        .unwrap();

        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_disk_logging_disabled();

        let missing = load_audit_plan(&coord, "nonexistent").await;
        assert!(matches!(missing, Err(ServiceError::NotFound(_))));

        let pool_plan = load_audit_plan(&coord, " pool-1 ").await.ok().unwrap();
        assert_eq!(pool_plan.pool_id, "pool-1");
        assert_eq!(pool_plan.pool_name, "Main Pool");
        assert_eq!(pool_plan.targets.len(), 1);
        assert_eq!(pool_plan.targets[0].id, "acc-live");
        assert_eq!(pool_plan.dangling_account_ids, vec!["acc-ghost"]);

        let global_plan = load_audit_plan(&coord, "   ").await.ok().unwrap();
        assert!(global_plan.pool_id.is_empty());
        assert_eq!(global_plan.targets.len(), 1);
        assert_eq!(global_plan.dangling_account_ids, vec!["acc-ghost"]);

        coord.shutdown_log_writer().await;
    }
}
