use super::classify::{
    account_is_drive_scoped, classify_audit_token_error, sanitize_audit_error_snippet,
};
use super::types::AuditAccountContext;
use super::AccountAuditItem;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::models::*;
use tokio::time::Instant;

pub(super) async fn probe_single_account_audit(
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
            let safe_msg = sanitize_audit_error_snippet(&msg);
            guard.mark_error();
            hub.pool()
                .record_pool_error(&acc.id, "", kind, 60, &safe_msg);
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

pub(super) async fn drain_audit_join_set(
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
