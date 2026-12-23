use super::plan::load_audit_plan;
use super::probe::{drain_audit_join_set, probe_single_account_audit};
use super::types::AuditAccountContext;
use super::AccountAuditOutcome;
use crate::api::services::{bad_request_service_err, ServiceError};
use crate::engine::SyncCoordinator;
use std::sync::Arc;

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
