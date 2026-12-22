use super::{internal_service_err, ServiceError};
use crate::engine::SyncCoordinator;
use crate::models::*;
use serde::Serialize;
use std::sync::Arc;

#[derive(Serialize)]
pub(in crate::api) struct PoolDriveRoleSummary {
    pub drive_id: String,
    pub drive_name: String,
    pub manager: usize,
    pub content_manager: usize,
    pub contributor: usize,
    pub commenter: usize,
    pub viewer: usize,
    pub no_access: usize,
    pub error: usize,
}

pub(in crate::api) struct ProbePoolRolesOutcome {
    pub pool_id: String,
    pub drives_probed: usize,
    pub roles: Vec<AccountDriveRole>,
    pub summary_by_drive: Vec<PoolDriveRoleSummary>,
}

fn select_pool_probe_target_drives(
    pool_id: &str,
    req_drive_id: &str,
    all_drives: Vec<DriveRecord>,
) -> Vec<DriveRecord> {
    if !req_drive_id.is_empty() {
        return all_drives
            .into_iter()
            .filter(|d| d.drive_id == req_drive_id)
            .collect();
    }
    let bound: Vec<DriveRecord> = all_drives
        .iter()
        .filter(|d| d.pool_id == pool_id)
        .cloned()
        .collect();
    if !bound.is_empty() {
        bound
    } else {
        all_drives
    }
}

async fn execute_pool_role_probes(
    coord: &SyncCoordinator,
    target_drives: &[DriveRecord],
    members: &[GoogleAccount],
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<Vec<AccountDriveRole>, ServiceError> {
    let is_shutting_down =
        |rx: &tokio::sync::watch::Receiver<bool>| *rx.borrow() || coord.is_shutting_down();

    let sem = Arc::new(tokio::sync::Semaphore::new(16));
    let mut join_set = tokio::task::JoinSet::new();
    let mut next_idx = 0usize;

    'outer: for drv in target_drives {
        for acc in members {
            if is_shutting_down(&shutdown_rx) {
                join_set.abort_all();
                break 'outer;
            }
            let permit = tokio::select! {
                biased;
                _ = crate::engine::wait_for_shutdown(&mut shutdown_rx) => {
                    join_set.abort_all();
                    break 'outer;
                }
                permit = sem.clone().acquire_owned() => permit.map_err(internal_service_err)?,
            };
            if is_shutting_down(&shutdown_rx) {
                drop(permit);
                join_set.abort_all();
                break 'outer;
            }
            let idx = next_idx;
            next_idx += 1;
            let hub = coord.gdrive.clone();
            let acc_c = acc.clone();
            let did = drv.drive_id.clone();
            let is_td = drv.is_team_drive;
            join_set.spawn(async move {
                let _permit = permit;
                (
                    idx,
                    hub.drive()
                        .probe_account_drive_role(&acc_c, &did, is_td)
                        .await,
                )
            });
        }
    }

    let mut indexed_roles = Vec::with_capacity(join_set.len());
    loop {
        if is_shutting_down(&shutdown_rx) {
            join_set.abort_all();
            break;
        }
        tokio::select! {
            biased;
            _ = crate::engine::wait_for_shutdown(&mut shutdown_rx) => {
                join_set.abort_all();
                break;
            }
            res = join_set.join_next() => {
                let Some(res) = res else {
                    break;
                };
                if let Ok(item) = res {
                    indexed_roles.push(item);
                }
            }
        }
    }
    indexed_roles.sort_by_key(|(idx, _)| *idx);
    Ok(indexed_roles.into_iter().map(|(_, r)| r).collect())
}

fn build_pool_drive_role_summaries(
    target_drives: &[DriveRecord],
    roles: &[AccountDriveRole],
) -> Vec<PoolDriveRoleSummary> {
    let mut summary_by_drive = Vec::with_capacity(target_drives.len());
    for drv in target_drives {
        let mut manager = 0usize;
        let mut content_manager = 0usize;
        let mut contributor = 0usize;
        let mut commenter = 0usize;
        let mut viewer = 0usize;
        let mut no_access = 0usize;
        let mut error = 0usize;
        for r in roles.iter().filter(|x| x.drive_id == drv.drive_id) {
            match r.role.as_str() {
                "manager" => manager += 1,
                "content_manager" => content_manager += 1,
                "contributor" => contributor += 1,
                "commenter" => commenter += 1,
                "viewer" => viewer += 1,
                "no_access" => no_access += 1,
                _ => error += 1,
            }
        }
        summary_by_drive.push(PoolDriveRoleSummary {
            drive_id: drv.drive_id.clone(),
            drive_name: drv.drive_name.clone(),
            manager,
            content_manager,
            contributor,
            commenter,
            viewer,
            no_access,
            error,
        });
    }
    summary_by_drive
}

pub(in crate::api) async fn probe_pool_drive_roles_service(
    coord: &SyncCoordinator,
    pool_id: &str,
    req_drive_id: &str,
    shutdown_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<ProbePoolRolesOutcome, ServiceError> {
    let pool_id_owned = pool_id.to_string();
    let (pool, all_drives, members) = coord
        .db
        .run_blocking(move |db| {
            let Some(pool) = db.get_pool(&pool_id_owned)? else {
                return Ok(None);
            };
            let all_drives = db.list_drives()?;
            let acc_map = db.get_accounts_by_ids(&pool.account_ids)?;
            let members: Vec<GoogleAccount> = pool
                .account_ids
                .iter()
                .filter_map(|aid| acc_map.get(aid).cloned())
                .collect();
            Ok(Some((pool, all_drives, members)))
        })
        .await
        .map_err(internal_service_err)?
        .ok_or_else(|| ServiceError::NotFound("号池不存在".to_string()))?;

    let target_drives = select_pool_probe_target_drives(&pool.id, req_drive_id.trim(), all_drives);
    if target_drives.is_empty() {
        return Err(ServiceError::BadRequest(
            "暂无可检测的目标网盘，请先在「网盘与目录树」添加网盘".to_string(),
        ));
    }

    let roles = execute_pool_role_probes(coord, &target_drives, &members, shutdown_rx).await?;
    if !roles.is_empty() {
        let _ = coord.db.upsert_account_drive_roles_batch(&roles).await;
    }

    let summary_by_drive = build_pool_drive_role_summaries(&target_drives, &roles);
    coord.emit_log(
        "INFO",
        "AccountPool",
        format!(
            "号池 '{}' 网盘权限检测完成：共检测 {} 个网盘 × {} 个成员",
            pool.name,
            target_drives.len(),
            members.len()
        ),
    );

    Ok(ProbePoolRolesOutcome {
        pool_id: pool.id,
        drives_probed: target_drives.len(),
        roles,
        summary_by_drive,
    })
}
