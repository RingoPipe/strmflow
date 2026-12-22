use super::{bad_request_service_err, internal_service_err, ServiceError};
use crate::db::DriveMetadataUpsert;
use crate::drive_role::{drive_role_cn_label, drive_role_rank, normalize_drive_role_target};
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::models::*;
use chrono::Utc;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::time::Instant;
use uuid::Uuid;

#[derive(Serialize)]
pub(in crate::api) struct AccountDriveRoleUpdateItem {
    pub drive_id: String,
    pub drive_name: String,
    pub ok: bool,
    pub action: String,
    pub effective_role: String,
    pub note: String,
    pub error: String,
}

pub(in crate::api) struct AccountDriveRoleUpdateOutcome {
    pub target_account_id: String,
    pub target_email: String,
    pub role: String,
    pub results: Vec<AccountDriveRoleUpdateItem>,
}

struct RoleUpdateContext {
    norm_role: &'static str,
    target_acc: GoogleAccount,
    target_email: String,
    admin_acc: GoogleAccount,
    drive_map: HashMap<String, DriveRecord>,
}

async fn load_and_validate_role_update_context(
    coord: &SyncCoordinator,
    target_id: &str,
    admin_account_id: &str,
    drive_ids: &[String],
    role: &str,
) -> Result<RoleUpdateContext, ServiceError> {
    let norm_role = normalize_drive_role_target(role).ok_or_else(|| {
        ServiceError::BadRequest(
            "无效的目标角色，仅支持 reader / commenter / writer / fileOrganizer / organizer / remove"
                .to_string(),
        )
    })?;

    if drive_ids.is_empty() {
        return Err(ServiceError::BadRequest(
            "请至少选择一个目标共享盘".to_string(),
        ));
    }

    let target_id_trimmed = target_id.trim().to_string();
    let admin_id_trimmed = admin_account_id.trim().to_string();
    let (target_acc_opt, admin_acc_opt, all_drives) = coord
        .db
        .run_blocking(move |db| {
            let target_acc = db.get_account(&target_id_trimmed)?;
            let admin_acc = db.get_account(&admin_id_trimmed)?;
            let all_drives = db.list_drives()?;
            Ok((target_acc, admin_acc, all_drives))
        })
        .await
        .map_err(bad_request_service_err)?;

    let target_acc =
        target_acc_opt.ok_or_else(|| ServiceError::NotFound("未找到目标账号".to_string()))?;
    let target_email = target_acc.email.trim().to_string();
    if target_email.is_empty() {
        return Err(ServiceError::BadRequest(
            "目标账号缺少邮箱地址，无法在共享盘中配置权限".to_string(),
        ));
    }

    let admin_acc = admin_acc_opt
        .ok_or_else(|| ServiceError::BadRequest("未找到指定的共享盘管理员账号".to_string()))?;
    if !admin_acc.enabled {
        return Err(ServiceError::BadRequest(
            "指定的共享盘管理员账号已禁用，请先启用或更换其他管理员".to_string(),
        ));
    }
    if admin_acc.read_only_lock {
        return Err(ServiceError::BadRequest(format!(
            "管理员账号「{}」当前已开启只读保护，请先关闭其只读保护或更换读写管理员",
            admin_acc.name
        )));
    }
    if target_acc.id == admin_acc.id && norm_role != "organizer" {
        return Err(ServiceError::BadRequest(
            "不能使用账号自身降级或移除自己的管理员权限，请改选其他共享盘管理员操作".to_string(),
        ));
    }

    let drive_map = all_drives
        .into_iter()
        .map(|d| (d.drive_id.clone(), d))
        .collect();
    Ok(RoleUpdateContext {
        norm_role,
        target_acc,
        target_email,
        admin_acc,
        drive_map,
    })
}

fn role_update_error_item(
    drive_id: String,
    drive_name: String,
    error: String,
) -> AccountDriveRoleUpdateItem {
    AccountDriveRoleUpdateItem {
        drive_id,
        drive_name,
        ok: false,
        action: "error".into(),
        effective_role: String::new(),
        note: String::new(),
        error,
    }
}

async fn apply_drive_role_change(
    coord: &SyncCoordinator,
    ctx: &RoleUpdateContext,
    drive_id: &str,
    direct_perm: Option<&DrivePermissionBrief>,
) -> Result<(String, String), String> {
    if ctx.norm_role == "remove" {
        if let Some(perm) = direct_perm {
            coord
                .gdrive
                .admin()
                .delete_drive_permission(&ctx.admin_acc, drive_id, &perm.id)
                .await
                .map_err(|e| format!("移除直加权限失败: {}", e))?;
            Ok(("removed".into(), String::new()))
        } else {
            Ok((
                "not_direct".into(),
                "未找到该账号的个人直加记录（如仍有访问权，说明权限继承自 Google 群组）".into(),
            ))
        }
    } else if let Some(perm) = direct_perm {
        if perm.role.eq_ignore_ascii_case(ctx.norm_role) {
            Ok(("unchanged".into(), String::new()))
        } else {
            coord
                .gdrive
                .admin()
                .update_drive_permission(&ctx.admin_acc, drive_id, &perm.id, ctx.norm_role)
                .await
                .map_err(|e| format!("更新共享盘角色失败: {}", e))?;
            Ok(("updated".into(), String::new()))
        }
    } else {
        coord
            .gdrive
            .admin()
            .create_drive_permission(
                &ctx.admin_acc,
                drive_id,
                "user",
                &ctx.target_email,
                ctx.norm_role,
            )
            .await
            .map_err(|e| format!("直加到共享盘失败: {}", e))?;
        Ok(("created".into(), String::new()))
    }
}

async fn update_single_drive_role(
    coord: &SyncCoordinator,
    ctx: &RoleUpdateContext,
    drv: &DriveRecord,
    target_email_low: &str,
) -> AccountDriveRoleUpdateItem {
    if !drv.is_team_drive {
        return role_update_error_item(
            drv.drive_id.clone(),
            drv.drive_name.clone(),
            "仅共享云端硬盘支持调整成员角色".into(),
        );
    }

    let perms = match coord
        .gdrive
        .admin()
        .list_drive_permissions(&ctx.admin_acc, &drv.drive_id)
        .await
    {
        Ok(p) => p,
        Err(e) => {
            return role_update_error_item(
                drv.drive_id.clone(),
                drv.drive_name.clone(),
                format!(
                    "读取共享盘成员失败（请确认管理员拥有 organizer 权限）: {}",
                    e
                ),
            );
        }
    };

    let direct_perm = perms.iter().find(|p| {
        p.perm_type.eq_ignore_ascii_case("user")
            && p.email_address.trim().to_lowercase() == target_email_low
    });

    let (action, mut note) = match apply_drive_role_change(coord, ctx, &drv.drive_id, direct_perm)
        .await
    {
        Ok(pair) => pair,
        Err(op_err) => {
            return role_update_error_item(drv.drive_id.clone(), drv.drive_name.clone(), op_err);
        }
    };

    if matches!(action.as_str(), "created" | "updated" | "removed") {
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    }

    let probed = coord
        .gdrive
        .drive()
        .probe_account_drive_role(&ctx.target_acc, &drv.drive_id, true)
        .await;
    let _ = coord.db.upsert_account_drive_role(&probed).await;

    if drive_role_rank(&probed.role) > drive_role_rank(ctx.norm_role) {
        note = format!(
            "云端实际生效角色为 {}（高于目标角色，可能继承自所属 Google 群组，Google Drive 按个人与群组取最高权限）",
            drive_role_cn_label(&probed.role)
        );
    }

    AccountDriveRoleUpdateItem {
        drive_id: drv.drive_id.clone(),
        drive_name: drv.drive_name.clone(),
        ok: true,
        action,
        effective_role: probed.role,
        note,
        error: String::new(),
    }
}

pub(in crate::api) async fn update_account_drive_roles_service(
    coord: &SyncCoordinator,
    target_id: &str,
    admin_account_id: &str,
    drive_ids: &[String],
    role: &str,
) -> Result<AccountDriveRoleUpdateOutcome, ServiceError> {
    let ctx =
        load_and_validate_role_update_context(coord, target_id, admin_account_id, drive_ids, role)
            .await?;

    let mut seen_ids = HashSet::new();
    let mut results: Vec<AccountDriveRoleUpdateItem> = Vec::new();
    let target_email_low = ctx.target_email.to_lowercase();

    for raw_did in drive_ids {
        let did = raw_did.trim();
        if did.is_empty() || !seen_ids.insert(did.to_string()) {
            continue;
        }
        let Some(drv) = ctx.drive_map.get(did) else {
            results.push(role_update_error_item(
                did.to_string(),
                did.to_string(),
                "共享盘不存在".into(),
            ));
            continue;
        };
        results.push(update_single_drive_role(coord, &ctx, drv, &target_email_low).await);
    }

    let ok_count = results.iter().filter(|r| r.ok).count();
    coord.emit_log(
        if ok_count == results.len() {
            "SUCCESS"
        } else {
            "WARN"
        },
        "DrivePerm",
        format!(
            "管理员「{}」调整账号「{}」在 {} 个共享盘的云端角色为 {}（成功 {}/{}）",
            ctx.admin_acc.name,
            ctx.target_acc.name,
            results.len(),
            ctx.norm_role,
            ok_count,
            results.len()
        ),
    );

    Ok(AccountDriveRoleUpdateOutcome {
        target_account_id: ctx.target_acc.id,
        target_email: mask_email(&ctx.target_acc.email),
        role: ctx.norm_role.to_string(),
        results,
    })
}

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

pub(in crate::api) struct ImportRcloneConfInput {
    pub rclone_conf: String,
    pub read_only_lock: bool,
    pub auto_add_team_drives: bool,
}

pub(in crate::api) struct ImportRcloneConfOutcome {
    pub accounts_added: usize,
    pub drives_added: usize,
}

fn parse_rclone_conf_sections(raw: &str) -> Vec<(String, HashMap<String, String>)> {
    let mut sections: Vec<(String, HashMap<String, String>)> = Vec::new();
    let mut cur_name = String::new();
    let mut cur_map: HashMap<String, String> = HashMap::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if !cur_name.is_empty() {
                sections.push((cur_name.clone(), cur_map.clone()));
                cur_map.clear();
            }
            cur_name = trimmed[1..trimmed.len() - 1].trim().to_string();
        } else if let Some((k, v)) = trimmed.split_once('=') {
            cur_map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    if !cur_name.is_empty() {
        sections.push((cur_name, cur_map));
    }
    sections
}

pub(in crate::api) async fn import_rclone_conf_service(
    coord: &SyncCoordinator,
    input: ImportRcloneConfInput,
) -> Result<ImportRcloneConfOutcome, ServiceError> {
    let sections = parse_rclone_conf_sections(&input.rclone_conf);
    if sections.is_empty() {
        return Err(ServiceError::BadRequest(
            "未解析到有效的 [remote] 配置段".to_string(),
        ));
    }

    let mut accounts_added = 0usize;
    let mut drives_added = 0usize;
    let mut reuse_by_refresh: HashMap<String, String> = HashMap::new();

    for (sec_name, kv) in sections {
        let cid = kv.get("client_id").cloned().unwrap_or_default();
        let csec = kv.get("client_secret").cloned().unwrap_or_default();
        let tok_raw = kv.get("token").cloned().unwrap_or_default();
        if cid.is_empty() || csec.is_empty() || tok_raw.is_empty() {
            continue;
        }
        let Ok(tok_json) = serde_json::from_str::<serde_json::Value>(&tok_raw) else {
            continue;
        };
        let Some(rt) = tok_json.get("refresh_token").and_then(|v| v.as_str()) else {
            continue;
        };

        let acc_id = if let Some(existing_id) = reuse_by_refresh.get(rt) {
            existing_id.clone()
        } else {
            let mut acc = GoogleAccount {
                id: Uuid::new_v4().to_string(),
                name: format!("Rclone导入 ({})", sec_name),
                email: String::new(),
                auth_type: GoogleAuthType::OAuth,
                client_id: cid,
                client_secret: csec,
                refresh_token: rt.to_string(),
                sa_private_key: String::new(),
                sa_project_id: String::new(),
                sa_token_uri: String::new(),
                oauth_scopes: String::new(),
                qps_limit: None,
                enabled: true,
                read_only_lock: input.read_only_lock,
                created_at: Utc::now(),
            };
            if let Ok(email) = coord.gdrive.auth().fetch_account_email(&acc).await {
                acc.email = email;
            }
            coord
                .db
                .upsert_account(&acc)
                .await
                .map_err(internal_service_err)?;
            reuse_by_refresh.insert(rt.to_string(), acc.id.clone());
            accounts_added += 1;
            acc.id
        };

        if input.auto_add_team_drives {
            if let Some(td) = kv.get("team_drive").filter(|s| !s.is_empty()) {
                coord
                    .db
                    .upsert_drive_metadata(DriveMetadataUpsert {
                        drive_id: td.clone(),
                        account_id: acc_id,
                        watch_account_id: String::new(),
                        pool_id: String::new(),
                        drive_name: sec_name.clone(),
                        remark: format!("来自 rclone [{}]", sec_name),
                        is_team_drive: true,
                    })
                    .await
                    .map_err(internal_service_err)?;
                drives_added += 1;
            }
        }
    }

    Ok(ImportRcloneConfOutcome {
        accounts_added,
        drives_added,
    })
}

pub(in crate::api) struct UpsertAccountInput {
    pub id: Option<String>,
    pub name: String,
    pub auth_type: Option<GoogleAuthType>,
    pub client_id: String,
    pub client_secret: String,
    pub refresh_token: String,
    pub sa_private_key: String,
    pub qps_limit: Option<f64>,
    pub enabled: bool,
    pub read_only_lock: Option<bool>,
}

struct ResolvedAccountCredentials {
    client_id: String,
    client_secret: String,
    refresh_token: String,
    sa_private_key: String,
    sa_project_id: String,
    sa_token_uri: String,
}

fn resolve_account_credentials(
    auth_type: GoogleAuthType,
    input: &UpsertAccountInput,
    existing: Option<&GoogleAccount>,
) -> Result<ResolvedAccountCredentials, ServiceError> {
    if auth_type == GoogleAuthType::ServiceAccount {
        let sa_private_key = if !input.sa_private_key.trim().is_empty() {
            input.sa_private_key.trim().to_string()
        } else if let Some(ex) = existing {
            ex.sa_private_key.clone()
        } else {
            return Err(ServiceError::BadRequest(
                "请通过批量导入 SA 或提供私钥".to_string(),
            ));
        };
        return Ok(ResolvedAccountCredentials {
            client_id: existing.map(|e| e.client_id.clone()).unwrap_or_default(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key,
            sa_project_id: existing
                .map(|e| e.sa_project_id.clone())
                .unwrap_or_default(),
            sa_token_uri: existing.map(|e| e.sa_token_uri.clone()).unwrap_or_default(),
        });
    }

    let client_id = if !input.client_id.trim().is_empty() {
        input.client_id.trim().to_string()
    } else if let Some(ex) = existing {
        ex.client_id.clone()
    } else {
        return Err(ServiceError::BadRequest("请填写 Client ID".to_string()));
    };
    let client_secret = if !input.client_secret.trim().is_empty() {
        input.client_secret.trim().to_string()
    } else if let Some(ex) = existing {
        ex.client_secret.clone()
    } else {
        return Err(ServiceError::BadRequest("请填写 Client Secret".to_string()));
    };
    let refresh_token = if !input.refresh_token.trim().is_empty() {
        input.refresh_token.trim().to_string()
    } else if let Some(ex) = existing {
        ex.refresh_token.clone()
    } else {
        return Err(ServiceError::BadRequest("请填写 Refresh Token".to_string()));
    };
    Ok(ResolvedAccountCredentials {
        client_id,
        client_secret,
        refresh_token,
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
    })
}

pub(in crate::api) async fn upsert_account_service(
    coord: &SyncCoordinator,
    input: UpsertAccountInput,
) -> Result<GoogleAccount, ServiceError> {
    let existing = if let Some(id) = input
        .id
        .as_ref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        coord
            .db
            .get_account(id)
            .await
            .map_err(internal_service_err)?
    } else {
        None
    };

    let auth_type = input
        .auth_type
        .or_else(|| existing.as_ref().map(|e| e.auth_type))
        .unwrap_or(GoogleAuthType::OAuth);
    let creds = resolve_account_credentials(auth_type, &input, existing.as_ref())?;

    let mut acc = GoogleAccount {
        id: existing
            .as_ref()
            .map(|e| e.id.clone())
            .or_else(|| {
                input
                    .id
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| Uuid::new_v4().to_string()),
        name: input.name.trim().to_string(),
        email: existing
            .as_ref()
            .map(|e| e.email.clone())
            .unwrap_or_default(),
        auth_type,
        client_id: creds.client_id,
        client_secret: creds.client_secret,
        refresh_token: creds.refresh_token,
        sa_private_key: creds.sa_private_key,
        sa_project_id: creds.sa_project_id,
        sa_token_uri: creds.sa_token_uri,
        oauth_scopes: existing
            .as_ref()
            .map(|e| e.oauth_scopes.clone())
            .unwrap_or_default(),
        qps_limit: input.qps_limit.filter(|q| *q > 0.0),
        enabled: input.enabled,
        read_only_lock: input
            .read_only_lock
            .or_else(|| existing.as_ref().map(|e| e.read_only_lock))
            .unwrap_or(true),
        created_at: existing
            .as_ref()
            .map(|e| e.created_at)
            .unwrap_or_else(Utc::now),
    };
    coord.gdrive.invalidate_account_cache(&acc.id);
    if !acc.is_service_account() {
        if let Ok(email) = coord.gdrive.auth().fetch_account_email(&acc).await {
            acc.email = email;
        }
    }
    coord
        .db
        .upsert_account(&acc)
        .await
        .map_err(internal_service_err)?;
    coord.emit_log(
        "SUCCESS",
        "Account",
        format!(
            "已保存 Google 凭证 '{}' ({})",
            acc.name,
            mask_email(&acc.email)
        ),
    );
    Ok(acc)
}

pub(in crate::api) struct ImportServiceAccountsInput {
    pub sa_json_text: String,
    pub name_prefix: String,
    pub read_only_lock: bool,
    pub qps_limit: Option<f64>,
    pub pool_id: String,
    pub new_pool_name: String,
}

pub(in crate::api) struct ImportServiceAccountsOutcome {
    pub created: usize,
    pub updated: usize,
    pub account_ids: Vec<String>,
    pub pool_id: Option<String>,
}

fn build_sa_import_items(
    parsed: &[crate::gdrive::ParsedServiceAccountJson],
    prefix: &str,
    qps_limit: Option<f64>,
    read_only_lock: bool,
) -> Vec<crate::db::ServiceAccountImportItem> {
    parsed
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let email = item.client_email.trim().to_string();
            let default_label = if !prefix.is_empty() {
                format!("{} #{}", prefix, idx + 1)
            } else if !item.project_id.trim().is_empty() {
                let short = email.split('@').next().unwrap_or("sa");
                format!("SA · {} ({})", short, item.project_id.trim())
            } else {
                format!("SA · {}", email.split('@').next().unwrap_or("account"))
            };
            crate::db::ServiceAccountImportItem {
                email,
                default_label,
                client_id: item.client_id.trim().to_string(),
                sa_private_key: item.private_key.trim().to_string(),
                sa_project_id: item.project_id.trim().to_string(),
                sa_token_uri: item.token_uri.trim().to_string(),
                qps_limit,
                read_only_lock,
            }
        })
        .collect()
}

async fn validate_sa_private_keys_blocking(
    items: Vec<crate::db::ServiceAccountImportItem>,
) -> Result<(), ServiceError> {
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let now_ts = Utc::now().timestamp();
        for item in &items {
            let dry_acc = GoogleAccount {
                id: String::new(),
                name: String::new(),
                email: item.email.clone(),
                auth_type: GoogleAuthType::ServiceAccount,
                client_id: item.client_id.clone(),
                client_secret: String::new(),
                refresh_token: String::new(),
                sa_private_key: item.sa_private_key.clone(),
                sa_project_id: item.sa_project_id.clone(),
                sa_token_uri: item.sa_token_uri.clone(),
                oauth_scopes: String::new(),
                qps_limit: item.qps_limit,
                enabled: true,
                read_only_lock: item.read_only_lock,
                created_at: Utc::now(),
            };
            crate::gdrive::sign_service_account_jwt(&dry_acc, now_ts)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| internal_service_err(format!("Service Account 密钥校验任务失败: {}", e)))?
    .map_err(bad_request_service_err)
}

pub(in crate::api) async fn import_service_accounts_service(
    coord: &SyncCoordinator,
    input: ImportServiceAccountsInput,
) -> Result<ImportServiceAccountsOutcome, ServiceError> {
    let parsed = crate::gdrive::parse_service_account_jsons(&input.sa_json_text)
        .map_err(bad_request_service_err)?;
    for item in &parsed {
        crate::models::validate_google_token_uri(&item.token_uri)
            .map_err(ServiceError::BadRequest)?;
    }

    let prefix = input.name_prefix.trim();
    let qps_limit = input.qps_limit.filter(|q| *q > 0.0);
    let items = build_sa_import_items(&parsed, prefix, qps_limit, input.read_only_lock);

    // Validate every PKCS#8 private key on the blocking pool before writing anything to SQLite.
    validate_sa_private_keys_blocking(items.clone()).await?;

    let pool_id = input.pool_id.trim().to_string();
    let new_pool_name = input.new_pool_name.trim().to_string();
    let (created, updated, account_ids, attached_pool_id) = coord
        .db
        .run_blocking_write(move |db| {
            db.import_service_accounts_tx(&items, &pool_id, &new_pool_name)
        })
        .await
        .map_err(internal_service_err)?;

    for aid in &account_ids {
        coord.gdrive.invalidate_account_cache(aid);
    }

    coord.emit_log(
        "SUCCESS",
        "Account",
        format!(
            "批量导入 Service Account 完成：新增 {}，更新 {}",
            created, updated
        ),
    );
    Ok(ImportServiceAccountsOutcome {
        created,
        updated,
        account_ids,
        pool_id: attached_pool_id,
    })
}
