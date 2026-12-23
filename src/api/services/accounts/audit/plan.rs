use super::types::{AuditLookupMaps, AuditPlan};
use crate::api::services::{bad_request_service_err, ServiceError};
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
        .map_err(bad_request_service_err)?;

    let acc_by_id: HashMap<String, GoogleAccount> = all_accounts
        .iter()
        .cloned()
        .map(|a| (a.id.clone(), a))
        .collect();

    let pool_id_trim = pool_id.trim().to_string();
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
            if let Some(a) = acc_by_id.get(aid) {
                list.push(a.clone());
            } else {
                dangling_account_ids.push(aid.clone());
            }
        }
        list
    } else {
        for p in &all_pools {
            for aid in &p.account_ids {
                if !acc_by_id.contains_key(aid) && !dangling_account_ids.contains(aid) {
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
