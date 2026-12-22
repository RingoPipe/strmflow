use super::err_resp;
use crate::drive_role::{drive_role_cn_label, drive_role_rank, normalize_drive_role_target};
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::models::*;
use axum::http::StatusCode;
use axum::Json;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::time::Instant;

pub(super) enum ServiceError {
    BadRequest(String),
    NotFound(String),
}

impl ServiceError {
    pub(super) fn into_api_error(self) -> (StatusCode, Json<serde_json::Value>) {
        match self {
            ServiceError::BadRequest(msg) => err_resp(StatusCode::BAD_REQUEST, msg),
            ServiceError::NotFound(msg) => err_resp(StatusCode::NOT_FOUND, msg),
        }
    }
}

fn internal_service_err(e: impl std::fmt::Display) -> ServiceError {
    ServiceError::BadRequest(e.to_string())
}

#[derive(Serialize)]
pub(super) struct AccountDriveRoleUpdateItem {
    pub drive_id: String,
    pub drive_name: String,
    pub ok: bool,
    pub action: String, // "created" | "updated" | "unchanged" | "removed" | "not_direct" | "error"
    pub effective_role: String,
    pub note: String,
    pub error: String,
}

pub(super) struct AccountDriveRoleUpdateOutcome {
    pub target_account_id: String,
    pub target_email: String,
    pub role: String,
    pub results: Vec<AccountDriveRoleUpdateItem>,
}

pub(super) async fn update_account_drive_roles_service(
    coord: &SyncCoordinator,
    target_id: &str,
    admin_account_id: &str,
    drive_ids: &[String],
    role: &str,
) -> Result<AccountDriveRoleUpdateOutcome, ServiceError> {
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
        .map_err(internal_service_err)?;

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

    let drive_map: HashMap<String, DriveRecord> = all_drives
        .into_iter()
        .map(|d| (d.drive_id.clone(), d))
        .collect();

    let mut seen_ids = HashSet::new();
    let mut results: Vec<AccountDriveRoleUpdateItem> = Vec::new();
    let target_email_low = target_email.to_lowercase();

    for raw_did in drive_ids {
        let did = raw_did.trim();
        if did.is_empty() || !seen_ids.insert(did.to_string()) {
            continue;
        }
        let Some(drv) = drive_map.get(did) else {
            results.push(AccountDriveRoleUpdateItem {
                drive_id: did.to_string(),
                drive_name: did.to_string(),
                ok: false,
                action: "error".into(),
                effective_role: String::new(),
                note: String::new(),
                error: "共享盘不存在".into(),
            });
            continue;
        };
        if !drv.is_team_drive {
            results.push(AccountDriveRoleUpdateItem {
                drive_id: drv.drive_id.clone(),
                drive_name: drv.drive_name.clone(),
                ok: false,
                action: "error".into(),
                effective_role: String::new(),
                note: String::new(),
                error: "仅共享云端硬盘支持调整成员角色".into(),
            });
            continue;
        }

        let perms = match coord
            .gdrive
            .list_drive_permissions(&admin_acc, &drv.drive_id)
            .await
        {
            Ok(p) => p,
            Err(e) => {
                results.push(AccountDriveRoleUpdateItem {
                    drive_id: drv.drive_id.clone(),
                    drive_name: drv.drive_name.clone(),
                    ok: false,
                    action: "error".into(),
                    effective_role: String::new(),
                    note: String::new(),
                    error: format!(
                        "读取共享盘成员失败（请确认管理员拥有 organizer 权限）: {}",
                        e
                    ),
                });
                continue;
            }
        };

        let direct_perm = perms.iter().find(|p| {
            p.perm_type.eq_ignore_ascii_case("user")
                && p.email_address.trim().to_lowercase() == target_email_low
        });

        let mut action = String::new();
        let mut op_err = String::new();
        let mut note = String::new();

        if norm_role == "remove" {
            if let Some(perm) = direct_perm {
                match coord
                    .gdrive
                    .delete_drive_permission(&admin_acc, &drv.drive_id, &perm.id)
                    .await
                {
                    Ok(()) => action = "removed".into(),
                    Err(e) => op_err = format!("移除直加权限失败: {}", e),
                }
            } else {
                action = "not_direct".into();
                note =
                    "未找到该账号的个人直加记录（如仍有访问权，说明权限继承自 Google 群组）".into();
            }
        } else if let Some(perm) = direct_perm {
            if perm.role.eq_ignore_ascii_case(norm_role) {
                action = "unchanged".into();
            } else {
                match coord
                    .gdrive
                    .update_drive_permission(&admin_acc, &drv.drive_id, &perm.id, norm_role)
                    .await
                {
                    Ok(()) => action = "updated".into(),
                    Err(e) => op_err = format!("更新共享盘角色失败: {}", e),
                }
            }
        } else {
            match coord
                .gdrive
                .create_drive_permission(
                    &admin_acc,
                    &drv.drive_id,
                    "user",
                    &target_email,
                    norm_role,
                )
                .await
            {
                Ok(()) => action = "created".into(),
                Err(e) => op_err = format!("直加到共享盘失败: {}", e),
            }
        }

        if !op_err.is_empty() {
            results.push(AccountDriveRoleUpdateItem {
                drive_id: drv.drive_id.clone(),
                drive_name: drv.drive_name.clone(),
                ok: false,
                action: "error".into(),
                effective_role: String::new(),
                note: String::new(),
                error: op_err,
            });
            continue;
        }

        if matches!(action.as_str(), "created" | "updated" | "removed") {
            tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        }

        let probed = coord
            .gdrive
            .probe_account_drive_role(&target_acc, &drv.drive_id, true)
            .await;
        let _ = coord.db.upsert_account_drive_role(&probed).await;

        if drive_role_rank(&probed.role) > drive_role_rank(norm_role) {
            note = format!(
                "云端实际生效角色为 {}（高于目标角色，可能继承自所属 Google 群组，Google Drive 按个人与群组取最高权限）",
                drive_role_cn_label(&probed.role)
            );
        }

        results.push(AccountDriveRoleUpdateItem {
            drive_id: drv.drive_id.clone(),
            drive_name: drv.drive_name.clone(),
            ok: true,
            action,
            effective_role: probed.role,
            note,
            error: String::new(),
        });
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
            admin_acc.name,
            target_acc.name,
            results.len(),
            norm_role,
            ok_count,
            results.len()
        ),
    );

    Ok(AccountDriveRoleUpdateOutcome {
        target_account_id: target_acc.id,
        target_email: mask_email(&target_acc.email),
        role: norm_role.to_string(),
        results,
    })
}

#[derive(Serialize)]
pub(super) struct AccountAuditItem {
    pub account_id: String,
    pub name: String,
    pub email: String,
    pub auth_type: GoogleAuthType,
    pub sa_project_id: String,
    pub enabled: bool,
    /// "ok" | "dead" | "no_drive_access" | "transient_error"
    pub status: String,
    pub latency_ms: u64,
    pub reason: String,
    pub pool_names: Vec<String>,
    pub bound_drives: Vec<String>,
    pub is_drive_primary: bool,
}

pub(super) struct AccountAuditOutcome {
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

pub(super) fn classify_audit_token_error(is_sa: bool, err_msg: &str) -> (&'static str, String) {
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

pub(super) async fn audit_accounts_service(
    coord: &SyncCoordinator,
    pool_id: &str,
) -> Result<AccountAuditOutcome, ServiceError> {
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

    let shared_drive_ids: HashSet<String> = all_drives
        .iter()
        .filter(|d| d.is_team_drive)
        .map(|d| d.drive_id.clone())
        .collect();

    let mut pools_by_acc: HashMap<String, Vec<String>> = HashMap::new();
    for p in &all_pools {
        for aid in &p.account_ids {
            pools_by_acc
                .entry(aid.clone())
                .or_default()
                .push(p.name.clone());
        }
    }

    let mut bound_by_acc: HashMap<String, (Vec<String>, bool)> = HashMap::new();
    for d in &all_drives {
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

    let sem = Arc::new(tokio::sync::Semaphore::new(12));
    let mut join_set = tokio::task::JoinSet::new();
    let mut shutdown_rx = coord.shutdown_rx();

    for (idx, acc) in targets.into_iter().enumerate() {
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
            permit = sem.clone().acquire_owned() => permit.map_err(internal_service_err)?,
        };
        if coord.is_shutting_down() {
            drop(permit);
            join_set.abort_all();
            break;
        }
        let hub = coord.gdrive.clone();
        let pool_names = pools_by_acc.get(&acc.id).cloned().unwrap_or_default();
        let (bound_drives, is_drive_primary) = bound_by_acc
            .get(&acc.id)
            .cloned()
            .unwrap_or_else(|| (Vec::new(), false));
        let acc_roles = roles_by_acc.get(&acc.id).cloned().unwrap_or_default();
        let has_shared_drives = !shared_drive_ids.is_empty();

        join_set.spawn(async move {
            let _permit = permit;
            let started = Instant::now();
            let guard = hub.begin_account_call(&acc.id);
            let is_sa = acc.is_service_account();
            let (status, reason) = match hub.get_access_token(&acc, true).await {
                Ok(_) => {
                    guard.mark_success();
                    if has_shared_drives
                        && account_is_drive_scoped(&acc)
                        && !acc_roles.is_empty()
                        && acc_roles.iter().all(|r| !r.can_read && r.role == "no_access")
                    {
                        (
                            "no_drive_access".to_string(),
                            format!(
                                "令牌有效，但在已检测的 {} 个共享盘中均无可读权限（可能未入盘/未加群）",
                                acc_roles.len()
                            ),
                        )
                    } else {
                        ("ok".to_string(), "令牌签发正常".to_string())
                    }
                }
                Err(e) => {
                    let msg = e.to_string();
                    let kind = GoogleDriveHub::classify_error(&msg);
                    guard.mark_error();
                    hub.record_pool_error(&acc.id, "", kind, 60, &msg);
                    let (st_str, friendly) = classify_audit_token_error(is_sa, &msg);
                    (st_str.to_string(), friendly)
                }
            };
            (
                idx,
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
                    pool_names,
                    bound_drives,
                    is_drive_primary,
                },
            )
        });
    }

    let mut indexed: Vec<(usize, AccountAuditItem)> = Vec::with_capacity(join_set.len());
    loop {
        if coord.is_shutting_down() {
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
                    indexed.push(item);
                }
            }
        }
    }
    indexed.sort_by_key(|(idx, _)| *idx);
    let items: Vec<AccountAuditItem> = indexed.into_iter().map(|(_, it)| it).collect();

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
        if dead_count > 0 || !dangling_account_ids.is_empty() {
            "WARN"
        } else {
            "INFO"
        },
        "AccountAudit",
        format!(
            "无效账号巡检完成（{}）：共 {} 个，正常 {}，确定失效 {}，无网盘权限 {}，临时异常 {}，悬空池引用 {}",
            if pool_name.is_empty() {
                "全部账号".to_string()
            } else {
                format!("号池「{}」", pool_name)
            },
            total,
            ok_count,
            dead_count,
            no_drive_count,
            transient_count,
            dangling_account_ids.len()
        ),
    );

    Ok(AccountAuditOutcome {
        pool_id: pool_id_trim,
        pool_name,
        total,
        ok_count,
        dead_count,
        no_drive_count,
        transient_count,
        dangling_account_ids,
        items,
    })
}

pub(super) struct DriveUpdateInput {
    pub account_id: Option<String>,
    pub watch_account_id: Option<String>,
    pub pool_id: Option<String>,
    pub pull_concurrency_mode: Option<String>,
    pub pull_concurrency: Option<usize>,
    pub pull_stream_cap: Option<usize>,
    pub drive_name: Option<String>,
    pub remark: String,
}

pub(super) struct DriveUpdateOutcome {
    pub drive: DriveRecord,
    pub notice: Option<String>,
}

struct PreparedDriveSettingsUpdate {
    outcome: crate::db::DriveSettingsUpdateOutcome,
    new_acc_name: Option<String>,
    new_watch_acc_name: Option<String>,
    old_watch_acc: Option<GoogleAccount>,
    new_eff_watch_label: Option<String>,
}

pub(super) async fn update_drive_remark_service(
    coord: &SyncCoordinator,
    id: &str,
    req: DriveUpdateInput,
) -> Result<DriveUpdateOutcome, ServiceError> {
    let id_owned = id.to_string();
    let prepared = coord
        .db
        .run_blocking_write(
            move |db| -> anyhow::Result<Result<PreparedDriveSettingsUpdate, ServiceError>> {
                let Some(current) = db.get_drive(&id_owned)? else {
                    return Ok(Err(ServiceError::NotFound("Drive not found".to_string())));
                };

                let mut new_acc_name: Option<String> = None;
                if let Some(new_acc_id) = req
                    .account_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    if new_acc_id != current.account_id {
                        let Some(new_acc) = db.get_account(new_acc_id)? else {
                            return Ok(Err(ServiceError::BadRequest(
                                "目标 Google 账号不存在".to_string(),
                            )));
                        };
                        new_acc_name = Some(new_acc.name);
                    }
                }

                let mut new_watch_acc_name: Option<String> = None;
                if let Some(wid) = req.watch_account_id.as_deref().map(str::trim) {
                    if !wid.is_empty() && wid != current.watch_account_id {
                        let Some(watch_acc) = db.get_account(wid)? else {
                            return Ok(Err(ServiceError::BadRequest(
                                "目标 Webhook 通知账号不存在".to_string(),
                            )));
                        };
                        new_watch_acc_name = Some(watch_acc.name);
                    }
                }

                if let Some(pid) = req.pool_id.as_deref().map(str::trim) {
                    if !pid.is_empty() && db.get_pool(pid)?.is_none() {
                        return Ok(Err(ServiceError::BadRequest("目标号池不存在".to_string())));
                    }
                }

                let settings = crate::db::DriveSettingsUpdate {
                    account_id: req.account_id,
                    watch_account_id: req.watch_account_id,
                    pool_id: req.pool_id,
                    pull_concurrency_mode: req.pull_concurrency_mode,
                    pull_concurrency: req.pull_concurrency,
                    pull_stream_cap: req.pull_stream_cap,
                    drive_name: req.drive_name,
                    remark: req.remark,
                };
                let Some(outcome) = db.update_drive_settings(&id_owned, &settings)? else {
                    return Ok(Err(ServiceError::NotFound("Drive not found".to_string())));
                };

                let (old_watch_acc, new_eff_watch_label) =
                    if let Some(ref cleared) = outcome.cleared_watch {
                        let old_acc = db.get_account(&cleared.account_id).ok().flatten();
                        let new_eff_id = outcome.drive.effective_watch_account_id().to_string();
                        let label = db
                            .get_account(&new_eff_id)
                            .ok()
                            .flatten()
                            .map(|a| a.name)
                            .unwrap_or(new_eff_id);
                        (old_acc, Some(label))
                    } else {
                        (None, None)
                    };

                Ok(Ok(PreparedDriveSettingsUpdate {
                    outcome,
                    new_acc_name,
                    new_watch_acc_name,
                    old_watch_acc,
                    new_eff_watch_label,
                }))
            },
        )
        .await
        .map_err(internal_service_err)??;

    let PreparedDriveSettingsUpdate {
        outcome,
        new_acc_name,
        new_watch_acc_name,
        old_watch_acc,
        new_eff_watch_label,
    } = prepared;
    let drive = outcome.drive;

    if let Some(acc_name) = new_acc_name {
        coord.emit_log(
            "INFO",
            "Drive",
            format!(
                "网盘 '{}' ({}) 已换绑主账号 -> '{}'",
                outcome.old_drive_name, drive.drive_id, acc_name
            ),
        );
    }

    if drive.watch_account_id.is_empty() && !outcome.old_watch_account_id.is_empty() {
        coord.emit_log(
            "INFO",
            "Drive",
            format!(
                "网盘 '{}' 已清除独立 Push 通知账号（回落跟随主账号）",
                outcome.old_drive_name
            ),
        );
    } else if let Some(watch_name) = new_watch_acc_name {
        coord.emit_log(
            "INFO",
            "Drive",
            format!(
                "网盘 '{}' ({}) 已切换 Webhook/增量通知账号 -> '{}'",
                outcome.old_drive_name, drive.drive_id, watch_name
            ),
        );
    }

    let mut notice: Option<String> = None;
    if let Some(cleared) = outcome.cleared_watch {
        if let Some(old_acc) = old_watch_acc {
            if !cleared.channel_id.is_empty() && !cleared.resource_id.is_empty() {
                if let Err(stop_err) = coord
                    .gdrive
                    .stop_watch_channel_interactive(
                        &old_acc,
                        &cleared.channel_id,
                        &cleared.resource_id,
                    )
                    .await
                {
                    tracing::warn!(
                        drive_id = %drive.drive_id,
                        channel_id = %cleared.channel_id,
                        error = %stop_err,
                        "Failed to stop previous watch channel after watch account update"
                    );
                }
            }
        }
        let new_label =
            new_eff_watch_label.unwrap_or_else(|| drive.effective_watch_account_id().to_string());
        notice = Some(format!(
            "Push 通知账号已变更为「{}」，原有 Push 通道已停用，请点击「注册Push」以新通知账号重新开启",
            new_label
        ));
    }

    if drive.drive_name != outcome.old_drive_name {
        coord.emit_log(
            "WARN",
            "Drive",
            format!(
                "网盘名称已从 '{}' 修改为 '{}'，目录树根节点名已同步更新，请核对依赖旧前缀的同步任务与 Rclone 映射",
                outcome.old_drive_name, drive.drive_name
            ),
        );
    }

    Ok(DriveUpdateOutcome { drive, notice })
}

#[cfg(test)]
#[path = "tests/services.rs"]
mod tests;

#[cfg(test)]
mod audit_cancel_tests {
    use super::*;
    use crate::db::Database;
    use crate::integrations::IntegrationDispatcher;
    use axum::{http::StatusCode, routing::post, Router};
    use chrono::Utc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[tokio::test]
    async fn test_audit_accounts_service_drop_and_shutdown_abort_tasks() {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_c = Arc::clone(&hits);
        let (entered_tx, mut entered_rx) = tokio::sync::watch::channel(0usize);
        let (release_tx, release_rx) = tokio::sync::watch::channel(false);

        let app = Router::new().route(
            "/token",
            post(move || {
                let hits = Arc::clone(&hits_c);
                let entered = entered_tx.clone();
                let mut rel = release_rx.clone();
                async move {
                    let count = hits.fetch_add(1, Ordering::SeqCst) + 1;
                    let _ = entered.send(count);
                    let _ = rel.wait_for(|&v| v).await;
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        r#"{"error":"server_error"}"#,
                    )
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("audit_cancel.db")).unwrap();
        let pem = crate::gdrive::test_sa_private_key_pem().to_string();
        let account_count = 20usize;
        let mut accounts = Vec::with_capacity(account_count);
        for i in 0..account_count {
            let acc = GoogleAccount {
                id: format!("sa-audit-cancel-{}", i),
                name: format!("SA Audit {}", i),
                email: format!("sa-audit-{}@demo.iam.gserviceaccount.com", i),
                auth_type: GoogleAuthType::ServiceAccount,
                client_id: String::new(),
                client_secret: String::new(),
                refresh_token: String::new(),
                sa_private_key: pem.clone(),
                sa_project_id: "proj-audit".into(),
                sa_token_uri: String::new(),
                oauth_scopes: String::new(),
                qps_limit: None,
                enabled: true,
                read_only_lock: true,
                created_at: Utc::now(),
            };
            db.upsert_account(&acc).await.unwrap();
            accounts.push(acc);
        }

        let gdrive = GoogleDriveHub::new("", 1000.0).unwrap();
        gdrive.set_test_token_uri_override(format!("http://{}/token", addr));
        let coord_drop = SyncCoordinator::new(
            db.clone(),
            gdrive.clone(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_disk_logging_disabled();

        // Dropping audit_accounts_service mid-flight aborts remaining tasks and stops pool error writes.
        {
            let fut = audit_accounts_service(&coord_drop, "");
            tokio::pin!(fut);
            tokio::select! {
                _ = &mut fut => panic!("audit_accounts_service should wait on release gate"),
                res = entered_rx.wait_for(|&n| n >= 1) => {
                    res.unwrap();
                }
            }
        }
        release_tx.send(true).unwrap();
        tokio::time::sleep(Duration::from_millis(80)).await;
        let hits_after_drop = hits.load(Ordering::SeqCst);
        assert!(
            hits_after_drop < account_count,
            "dropping audit_accounts_service must abort remaining tasks, got {}/{}",
            hits_after_drop,
            account_count
        );
        let health = gdrive.get_account_health_snapshots(&accounts);
        assert!(
            health
                .iter()
                .all(|h| h.total_errors == 0 && h.consecutive_failures == 0 && h.inflight == 0),
            "aborted audit tasks must not mutate pool error state: {:?}",
            health
        );
        coord_drop.shutdown_log_writer().await;

        // Triggering shutdown_rx mid-flight aborts remaining audit tasks promptly.
        hits.store(0, Ordering::SeqCst);
        release_tx.send(false).unwrap();
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let coord_sd = SyncCoordinator::new(db, gdrive, IntegrationDispatcher::new().unwrap())
            .with_disk_logging_disabled()
            .with_shutdown_rx(shutdown_rx);

        let fut = audit_accounts_service(&coord_sd, "");
        tokio::pin!(fut);
        tokio::select! {
            _ = &mut fut => panic!("audit_accounts_service should wait before shutdown"),
            res = entered_rx.wait_for(|&n| n >= 1) => {
                res.unwrap();
            }
        }
        shutdown_tx.send(true).unwrap();
        let outcome = tokio::time::timeout(Duration::from_secs(3), fut)
            .await
            .expect("audit_accounts_service must exit promptly on shutdown")
            .ok()
            .expect("audit_accounts_service should succeed on shutdown");
        let hits_after_shutdown = hits.load(Ordering::SeqCst);
        assert!(
            hits_after_shutdown < account_count,
            "shutdown must abort remaining audit tasks, got {}/{} (total={})",
            hits_after_shutdown,
            account_count,
            outcome.total
        );

        srv.abort();
        coord_sd.shutdown_log_writer().await;
    }
}
