use super::approval_delete::{
    execute_delete_approval_batch_with_job, resolve_delete_approval_target,
};
use super::approval_oversized::{
    execute_oversized_meta_approval_batch, execute_oversized_meta_approval_batch_with_job,
    validate_oversized_meta_selected_keys,
};
use crate::engine::{ApprovalBatchInFlightError, ApprovalBatchNotFoundError, SyncCoordinator};
use crate::models::{ApprovalBatchKind, SyncExecutionStats, TaskRunStartResponse};
use anyhow::{anyhow, bail, Result};
use std::time::Instant;

/// Claims a pending approval batch and spawns its execution in a tracked background job,
/// returning the `job_id` immediately to avoid HTTP reverse-proxy timeouts.
pub(super) async fn spawn_approve_pending_batch_with_selection(
    coord: &SyncCoordinator,
    batch_id: &str,
    selected_keys: Option<Vec<String>>,
) -> Result<TaskRunStartResponse> {
    if coord.is_shutting_down() {
        bail!("服务正在关闭，无法启动审批任务");
    }
    let claim_guard = coord
        .try_claim_pending_approval(batch_id)
        .ok_or_else(|| ApprovalBatchInFlightError::new(batch_id))?;
    let batch = coord
        .db
        .get_pending_approval(batch_id)
        .await?
        .ok_or_else(|| ApprovalBatchNotFoundError::new(batch_id))?;

    let (action_label, initial_phase) = match batch.kind {
        ApprovalBatchKind::OversizedMeta => {
            validate_oversized_meta_selected_keys(selected_keys.as_deref())?;
            coord
                .db
                .get_task(&batch.task_id)
                .await?
                .ok_or_else(|| anyhow!("关联同步任务 '{}' 不存在", batch.task_id))?;
            ("放行拉取超大元数据", "正在准备流式下载...")
        }
        ApprovalBatchKind::DeleteCircuitBreaker => {
            let cfg = coord.db.load_config()?;
            resolve_delete_approval_target(coord, &batch, &cfg).await?;
            ("放行挂起删除批次", "正在等待目录锁...")
        }
        ApprovalBatchKind::MediaMigration => {
            bail!("媒体归档审批批次请通过媒体迁移审批入口执行")
        }
    };

    let job_guard = coord.begin_job(
        "approval_execute",
        &batch.task_id,
        &batch.task_name,
        action_label,
        initial_phase,
    );
    let job_id = job_guard.id().to_string();
    let task_name = batch.task_name.clone();
    let coord_bg = coord.clone();
    let t0 = Instant::now();

    let spawned = coord.spawn_background_task(async move {
        let _claim_guard = claim_guard;
        let batch_kind = batch.kind;
        let batch_task_name = batch.task_name.clone();
        let res = match batch_kind {
            ApprovalBatchKind::OversizedMeta => {
                execute_oversized_meta_approval_batch_with_job(
                    &coord_bg,
                    batch,
                    selected_keys,
                    t0,
                    job_guard,
                )
                .await
            }
            ApprovalBatchKind::DeleteCircuitBreaker => {
                execute_delete_approval_batch_with_job(&coord_bg, batch, t0, job_guard).await
            }
            ApprovalBatchKind::MediaMigration => {
                Err(anyhow!("媒体归档审批批次请通过媒体迁移审批入口执行"))
            }
        };
        if let Err(err) = res {
            let scope = match batch_kind {
                ApprovalBatchKind::OversizedMeta => "OversizedMetaGuard",
                ApprovalBatchKind::DeleteCircuitBreaker => "DeleteGuard",
                ApprovalBatchKind::MediaMigration => "MediaMigrate",
            };
            coord_bg.emit_log(
                "ERROR",
                scope,
                format!("后台执行任务 '{}' 的审批批次失败: {}", batch_task_name, err),
            );
        }
    });

    if !spawned {
        bail!("服务正在关闭，无法启动审批任务");
    }

    Ok(TaskRunStartResponse {
        started: true,
        job_id,
        message: format!(
            "已启动「{}」后台{}，可在顶部进度条查看实时进度或随时停止",
            task_name, action_label
        ),
    })
}

pub(super) async fn approve_pending_batch_with_selection(
    coord: &SyncCoordinator,
    batch_id: &str,
    selected_keys: Option<Vec<String>>,
) -> Result<SyncExecutionStats> {
    let _claim_guard = coord
        .try_claim_pending_approval(batch_id)
        .ok_or_else(|| anyhow!("待审批批次 '{}' 正在执行中", batch_id))?;
    let t0 = Instant::now();
    let batch = coord
        .db
        .get_pending_approval(batch_id)
        .await?
        .ok_or_else(|| anyhow!("待审批批次 '{}' 不存在", batch_id))?;
    if batch.kind == ApprovalBatchKind::OversizedMeta {
        return execute_oversized_meta_approval_batch(coord, batch, selected_keys, t0).await;
    }
    if batch.kind == ApprovalBatchKind::MediaMigration {
        bail!("媒体归档审批批次请通过媒体迁移审批入口执行");
    }
    let job_guard = coord.begin_job(
        "approval_execute",
        &batch.task_id,
        &batch.task_name,
        "放行挂起删除批次",
        "正在等待目录锁...",
    );
    execute_delete_approval_batch_with_job(coord, batch, t0, job_guard).await
}

pub(super) async fn reject_pending_batch(
    coord: &SyncCoordinator,
    batch_id: &str,
    mute_task_reminder: bool,
) -> Result<()> {
    let _claim_guard = coord
        .try_claim_pending_approval(batch_id)
        .ok_or_else(|| ApprovalBatchInFlightError::new(batch_id))?;
    let Some(batch) = coord.db.get_pending_approval(batch_id).await? else {
        return Ok(());
    };
    match batch.kind {
        ApprovalBatchKind::DeleteCircuitBreaker => {
            let _ = coord.db.take_pending_approval(batch_id).await?;
            coord.emit_log("INFO", "CircuitBreaker", "已丢弃挂起的批量删除批次");
        }
        ApprovalBatchKind::OversizedMeta => {
            let pairs: Vec<(String, i64)> = batch
                .oversized_meta_items
                .iter()
                .map(|i| (i.item_key.clone(), i.file_size))
                .collect();
            let cnt = pairs.len();
            coord
                .db
                .record_ignored_oversized_meta(&batch.task_id, pairs)
                .await?;
            if mute_task_reminder {
                if let Some(mut task) = coord.db.get_task(&batch.task_id).await? {
                    task.oversized_meta_approval_enabled = false;
                    coord.db.upsert_task(&task).await?;
                }
            }
            let _ = coord.db.take_pending_approval(batch_id).await?;
            if mute_task_reminder {
                crate::metrics::record_oversized_meta_action("muted");
                tracing::info!(
                    task_id = %batch.task_id,
                    batch_id = %batch.id,
                    item_count = cnt,
                    "Muted oversized metadata approval reminders for task"
                );
                coord.emit_log(
                    "INFO",
                    "OversizedMetaGuard",
                    format!(
                        "已忽略任务 '{}' 的 {} 个超大元数据并关闭该任务的超大元数据提醒",
                        batch.task_name, cnt
                    ),
                );
            } else {
                crate::metrics::record_oversized_meta_action("rejected");
                tracing::info!(
                    task_id = %batch.task_id,
                    batch_id = %batch.id,
                    item_count = cnt,
                    "Rejected oversized metadata approval batch"
                );
                coord.emit_log(
                    "INFO",
                    "OversizedMetaGuard",
                    format!(
                        "已忽略任务 '{}' 的 {} 个超大元数据（后续不再重复提醒）",
                        batch.task_name, cnt
                    ),
                );
            }
        }
        ApprovalBatchKind::MediaMigration => {
            let _ = coord.db.take_pending_approval(batch_id).await?;
            coord.emit_log(
                "INFO",
                "MediaMigrate",
                format!("已忽略待审核媒体归档批次 '{}'", batch.task_name),
            );
        }
    }
    Ok(())
}
