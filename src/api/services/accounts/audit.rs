use super::super::{bad_request_service_err, ServiceError};
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::models::*;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::time::Instant;

#[derive(Serialize)]
pub(in crate::api) struct AccountAuditItem {
    pub account_id: String,
    pub name: String,
    pub email: String,
    pub auth_type: GoogleAuthType,
    pub sa_project_id: String,
    pub enabled: bool,
    pub status: String,
    pub latency_ms: u64,
    pub reason: String,
    pub pool_names: Vec<String>,
    pub bound_drives: Vec<String>,
    pub is_drive_primary: bool,
}

pub(in crate::api) struct AccountAuditOutcome {
    pub pool_id: String,
    pub pool_name: String,
    pub total: usize,
    pub ok_count: usize,
    pub dead_count: usize,
    pub no_drive_count: usize,
    pub transient_count: usize,
    pub dangling_account_ids: Vec<String>,
    pub items: Vec<AccountAuditItem>,
}

pub(in crate::api) fn classify_audit_token_error(
    is_sa: bool,
    err_msg: &str,
) -> (&'static str, String) {
    let low = err_msg.to_ascii_lowercase();
    let is_permanent = low.contains("invalid_grant")
        || low.contains("account not found")
        || low.contains("invalid jwt signature")
        || low.contains("invalid_client")
        || low.contains("deleted_client")
        || low.contains("unauthorized_client")
        || low.contains("token has been expired or revoked")
        || low.contains("pkcs8")
        || low.contains("private_key")
        || low.contains("缺少 client_email")
        || low.contains("缺少 refresh_token")
        || low.contains("http 400")
        || low.contains("http 401")
        || low.contains("status 400")
        || low.contains("status 401")
        || low.contains("(400)")
        || low.contains("(401)")
        || low.contains("400 bad request")
        || low.contains("401 unauthorized");

    let snippet: String = err_msg.chars().take(180).collect();
    if is_permanent {
        let prefix = if is_sa {
            "SA 凭证永久失效（云端 SA 可能已被删除或私钥吊销）"
        } else {
            "OAuth 凭证永久失效（令牌已过期、被撤销或客户端无效）"
        };
        ("dead", format!("{}：{}", prefix, snippet))
    } else {
        (
            "transient_error",
            format!("临时网络或限流波动（建议稍后复测，请勿误删）：{}", snippet),
        )
    }
}

fn account_is_drive_scoped(acc: &GoogleAccount) -> bool {
    if acc.is_service_account() {
        return true;
    }
    let scopes = acc.oauth_scopes.trim().to_ascii_lowercase();
    scopes.is_empty() || scopes.contains("/auth/drive")
}

struct AuditLookupMaps {
    shared_drive_ids: HashSet<String>,
    pools_by_acc: HashMap<String, Vec<String>>,
    bound_by_acc: HashMap<String, (Vec<String>, bool)>,
    roles_by_acc: HashMap<String, Vec<AccountDriveRole>>,
}

struct AuditPlan {
    pool_id: String,
    pool_name: String,
    targets: Vec<GoogleAccount>,
    dangling_account_ids: Vec<String>,
    maps: AuditLookupMaps,
}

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

async fn load_audit_plan(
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

struct AuditAccountContext {
    pool_names: Vec<String>,
    bound_drives: Vec<String>,
    is_drive_primary: bool,
    acc_roles: Vec<AccountDriveRole>,
    has_shared_drives: bool,
}

async fn probe_single_account_audit(
    hub: GoogleDriveHub,
    acc: GoogleAccount,
    ctx: AuditAccountContext,
) -> AccountAuditItem {
    let started = Instant::now();
    let guard = hub.pool().begin_account_call(&acc.id);
    let is_sa = acc.is_service_account();
    let (status, reason) = match hub.auth().get_access_token(&acc, true).await {
        Ok(_) => {
            guard.mark_success();
            if ctx.has_shared_drives
                && account_is_drive_scoped(&acc)
                && !ctx.acc_roles.is_empty()
                && ctx
                    .acc_roles
                    .iter()
                    .all(|r| !r.can_read && r.role == "no_access")
            {
                (
                    "no_drive_access".to_string(),
                    format!(
                        "令牌有效，但在已检测的 {} 个共享盘中均无可读权限（可能未入盘/未加群）",
                        ctx.acc_roles.len()
                    ),
                )
            } else {
                ("ok".to_string(), "令牌签发正常".to_string())
            }
        }
        Err(e) => {
            let msg = e.to_string();
            let kind = crate::gdrive::classify_error(&msg);
            guard.mark_error();
            hub.pool().record_pool_error(&acc.id, "", kind, 60, &msg);
            let (st_str, friendly) = classify_audit_token_error(is_sa, &msg);
            (st_str.to_string(), friendly)
        }
    };
    AccountAuditItem {
        account_id: acc.id,
        name: acc.name,
        email: mask_email(&acc.email),
        auth_type: acc.auth_type,
        sa_project_id: acc.sa_project_id,
        enabled: acc.enabled,
        status,
        latency_ms: started.elapsed().as_millis() as u64,
        reason,
        pool_names: ctx.pool_names,
        bound_drives: ctx.bound_drives,
        is_drive_primary: ctx.is_drive_primary,
    }
}

async fn drain_audit_join_set(
    coord: &SyncCoordinator,
    mut join_set: tokio::task::JoinSet<(usize, AccountAuditItem)>,
    shutdown_rx: &mut tokio::sync::watch::Receiver<bool>,
) -> Vec<AccountAuditItem> {
    let mut indexed: Vec<(usize, AccountAuditItem)> = Vec::with_capacity(join_set.len());
    loop {
        if coord.is_shutting_down() {
            join_set.abort_all();
            break;
        }
        tokio::select! {
            biased;
            _ = crate::engine::wait_for_shutdown(shutdown_rx) => {
                join_set.abort_all();
                break;
            }
            res = join_set.join_next() => {
                let Some(res) = res else {
                    break;
                };
                if let Ok(item) = res {
                    indexed.push(item);
                }
            }
        }
    }
    indexed.sort_by_key(|(idx, _)| *idx);
    indexed.into_iter().map(|(_, it)| it).collect()
}

pub(in crate::api) async fn audit_accounts_service(
    coord: &SyncCoordinator,
    pool_id: &str,
) -> Result<AccountAuditOutcome, ServiceError> {
    let plan = load_audit_plan(coord, pool_id).await?;
    let sem = Arc::new(tokio::sync::Semaphore::new(12));
    let mut join_set = tokio::task::JoinSet::new();
    let mut shutdown_rx = coord.shutdown_rx();
    let has_shared_drives = !plan.maps.shared_drive_ids.is_empty();

    for (idx, acc) in plan.targets.into_iter().enumerate() {
        if coord.is_shutting_down() {
            join_set.abort_all();
            break;
        }
        let permit = tokio::select! {
            biased;
            _ = crate::engine::wait_for_shutdown(&mut shutdown_rx) => {
                join_set.abort_all();
                break;
            }
            permit = sem.clone().acquire_owned() => permit.map_err(bad_request_service_err)?,
        };
        if coord.is_shutting_down() {
            drop(permit);
            join_set.abort_all();
            break;
        }
        let hub = coord.gdrive.clone();
        let pool_names = plan
            .maps
            .pools_by_acc
            .get(&acc.id)
            .cloned()
            .unwrap_or_default();
        let (bound_drives, is_drive_primary) = plan
            .maps
            .bound_by_acc
            .get(&acc.id)
            .cloned()
            .unwrap_or_else(|| (Vec::new(), false));
        let acc_roles = plan
            .maps
            .roles_by_acc
            .get(&acc.id)
            .cloned()
            .unwrap_or_default();

        join_set.spawn(async move {
            let _permit = permit;
            let ctx = AuditAccountContext {
                pool_names,
                bound_drives,
                is_drive_primary,
                acc_roles,
                has_shared_drives,
            };
            (idx, probe_single_account_audit(hub, acc, ctx).await)
        });
    }

    let items = drain_audit_join_set(coord, join_set, &mut shutdown_rx).await;
    let total = items.len();
    let ok_count = items.iter().filter(|i| i.status == "ok").count();
    let dead_count = items.iter().filter(|i| i.status == "dead").count();
    let no_drive_count = items
        .iter()
        .filter(|i| i.status == "no_drive_access")
        .count();
    let transient_count = items
        .iter()
        .filter(|i| i.status == "transient_error")
        .count();

    coord.emit_log(
        if dead_count > 0 || !plan.dangling_account_ids.is_empty() {
            "WARN"
        } else {
            "INFO"
        },
        "AccountAudit",
        format!(
            "无效账号巡检完成（{}）：共 {} 个，正常 {}，确定失效 {}，无网盘权限 {}，临时异常 {}，悬空池引用 {}",
            if plan.pool_name.is_empty() {
                "全部账号".to_string()
            } else {
                format!("号池「{}」", plan.pool_name)
            },
            total,
            ok_count,
            dead_count,
            no_drive_count,
            transient_count,
            plan.dangling_account_ids.len()
        ),
    );

    Ok(AccountAuditOutcome {
        pool_id: plan.pool_id,
        pool_name: plan.pool_name,
        total,
        ok_count,
        dead_count,
        no_drive_count,
        transient_count,
        dangling_account_ids: plan.dangling_account_ids,
        items,
    })
}
