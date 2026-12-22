use super::super::helpers::{is_pure_attribute_touch, should_use_sync_rclone_barrier};
use super::super::locks::sleep_cancellable;
use super::super::overlay::ResolvedCloudChange;
use super::super::SyncCoordinator;
use super::{IncrementalRunCtx, ReconcileOutcome, StagedIncrementalWindow};
use crate::integrations::{optimize_downstream_events, RcloneRefreshHint};
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;
use std::time::Duration;

#[derive(Debug, Clone)]
pub(in crate::engine) struct PendingBroadcast {
    pub(in crate::engine) event_kind: String,
    pub(in crate::engine) title: String,
    pub(in crate::engine) body: String,
}

#[derive(Debug, Clone)]
pub(in crate::engine) struct PendingTaskDownstream {
    pub(in crate::engine) cfg: AppConfig,
    pub(in crate::engine) task_name: String,
    pub(in crate::engine) drive_id: String,
    pub(in crate::engine) protected_roots: Vec<String>,
    pub(in crate::engine) downstream_events: Vec<DownstreamChangeEvent>,
    pub(in crate::engine) broadcast_event: String,
    pub(in crate::engine) broadcast_title: String,
    pub(in crate::engine) stats: SyncExecutionStats,
    pub(in crate::engine) extra_broadcasts: Vec<PendingBroadcast>,
}

/// Dispatches collected downstream Emby, webhook, and broadcast notifications.
/// Caller MUST NOT hold `drive_locks`.
pub(super) async fn dispatch_pending_downstream(
    coord: &SyncCoordinator,
    items: Vec<PendingTaskDownstream>,
) {
    for item in items {
        for alert in item.extra_broadcasts {
            let _ = coord
                .dispatcher
                .broadcast_notification(
                    &item.cfg,
                    &coord.gdrive.get_client(),
                    &alert.event_kind,
                    &alert.title,
                    &alert.body,
                )
                .await;
        }
        if !item.downstream_events.is_empty() {
            let has_enabled_emby =
                item.cfg.emby_servers.iter().any(|s| {
                    s.enabled && !s.host.trim().is_empty() && !s.api_key.trim().is_empty()
                });
            let has_enabled_webhook = item
                .cfg
                .outbound_webhooks
                .iter()
                .any(|h| h.enabled && !h.url.trim().is_empty());
            let optimized = if has_enabled_emby || has_enabled_webhook {
                optimize_downstream_events(&item.downstream_events, &item.protected_roots)
            } else {
                Vec::new()
            };
            let proxy_client = coord.gdrive.get_client();
            let (emby_logs, webhook_report, _notify_logs) = tokio::join!(
                async {
                    if has_enabled_emby {
                        coord
                            .dispatcher
                            .notify_emby_changes_preoptimized(
                                &item.cfg.emby_servers,
                                &optimized,
                                &item.downstream_events,
                                &item.protected_roots,
                            )
                            .await
                    } else {
                        Vec::new()
                    }
                },
                async {
                    if has_enabled_webhook {
                        coord
                            .dispatcher
                            .notify_outbound_webhooks_preoptimized_report(
                                &item.cfg.outbound_webhooks,
                                &item.task_name,
                                &item.drive_id,
                                &optimized,
                            )
                            .await
                    } else {
                        crate::integrations::DispatchReport::default()
                    }
                },
                coord.dispatcher.broadcast_sync_notification(
                    &item.cfg,
                    &proxy_client,
                    &item.broadcast_event,
                    &item.broadcast_title,
                    &item.stats,
                    &item.downstream_events,
                ),
            );
            for m in emby_logs {
                coord.emit_log("INFO", "Emby", m);
            }
            for (is_failure, m) in webhook_report.into_classified_logs() {
                let level = if is_failure { "WARN" } else { "INFO" };
                coord.emit_log(level, "Webhook", m);
            }
        }
    }
}

pub(super) async fn dispatch_post_commit_incremental_notifications(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    window: &StagedIncrementalWindow,
    pending_downstream: Vec<PendingTaskDownstream>,
    ctrl: Option<&JobControl>,
) {
    if window.deferred_rclone_alist {
        let _ = dispatch_rclone_and_alist_refresh(
            coord,
            cfg,
            &window.rclone_hints,
            &window.alist_refresh_paths,
            false,
            ctrl,
        )
        .await;
    }
    if !pending_downstream.is_empty() {
        dispatch_pending_downstream(coord, pending_downstream).await;
    }
}

pub(super) fn collect_refresh_hints(
    resolved_changes: &[ResolvedCloudChange],
) -> (Vec<RcloneRefreshHint>, Vec<(String, bool)>) {
    let mut rclone_hints: Vec<RcloneRefreshHint> = Vec::new();
    let mut alist_refresh_paths: Vec<(String, bool)> = Vec::new();
    for rc in resolved_changes {
        // Skip pure permission/attribute touches (same path, unchanged MD5/size, or untouched dir)
        // so bulk permission storms never flood Rclone/Alist or trigger root recursive refreshes.
        if is_pure_attribute_touch(
            rc.is_dir,
            rc.old_path.as_deref(),
            rc.new_path.as_deref(),
            &rc.old_md5,
            rc.old_size,
            rc.new_node.as_ref(),
        ) {
            continue;
        }
        if let Some(ref op) = rc.old_path {
            rclone_hints.push(RcloneRefreshHint {
                path: op.clone(),
                is_dir: rc.is_dir,
                is_deleted: true,
            });
            alist_refresh_paths.push((op.clone(), rc.is_dir));
        }
        if let Some(ref np) = rc.new_path {
            rclone_hints.push(RcloneRefreshHint {
                path: np.clone(),
                is_dir: rc.is_dir,
                is_deleted: false,
            });
            alist_refresh_paths.push((np.clone(), rc.is_dir));
        }
    }
    (rclone_hints, alist_refresh_paths)
}

pub(super) async fn maybe_run_sync_rclone_barrier(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    base_token: &str,
    rclone_hints: &[RcloneRefreshHint],
    alist_refresh_paths: &[(String, bool)],
) -> Result<Option<bool>> {
    if ctx.dry_run || rclone_hints.is_empty() {
        return Ok(Some(false));
    }
    // Consecutive deferred retries replay the same `base_token` delta window; skip
    // redundant Rclone/Alist refreshes that already ran on the initial attempt.
    if coord.consecutive_token_deferral_count(ctx.drive_id, base_token) >= 1 {
        return Ok(Some(false));
    }
    if !should_use_sync_rclone_barrier(ctx.tasks, ctx.cfg) {
        return Ok(Some(true));
    }
    // Run Rclone barrier wait + Alist refresh OUTSIDE `drive_locks` while ensuring
    // Rclone barrier completes BEFORE local-mount tasks read from mount.
    dispatch_rclone_and_alist_refresh(
        coord,
        ctx.cfg,
        rclone_hints,
        alist_refresh_paths,
        true,
        ctx.ctrl_ref(),
    )
    .await?;
    let cur_token = coord
        .db
        .get_drive(ctx.drive_id)
        .await?
        .map(|d| d.start_page_token)
        .unwrap_or_default();
    if cur_token != base_token {
        return Ok(None);
    }
    Ok(Some(false))
}

pub(super) fn emit_incremental_completion_events(
    coord: &SyncCoordinator,
    drive_id: &str,
    drive_name: &str,
    trigger_source: &str,
    all_reports: &[SyncExecutionStats],
    approvals_persisted: bool,
) {
    if trigger_source == "WorkflowIncremental" {
        return;
    }
    let total_created: usize = all_reports.iter().map(|r| r.strm_created).sum();
    let total_deleted: usize = all_reports.iter().map(|r| r.strm_deleted).sum();
    let any_cb = approvals_persisted && all_reports.iter().any(|r| r.circuit_breaker_triggered);
    coord.emit_internal_event(
        "drive_push_completed",
        Some(drive_id.to_string()),
        None,
        serde_json::json!({
            "drive_id": drive_id,
            "drive_name": drive_name,
            "trigger_source": trigger_source,
            "strm_created": total_created,
            "strm_deleted": total_deleted,
        }),
    );
    if any_cb {
        coord.emit_internal_event(
            "circuit_breaker_triggered",
            Some(drive_id.to_string()),
            None,
            serde_json::json!({
                "drive_id": drive_id,
                "drive_name": drive_name,
            }),
        );
    }
}

pub(super) async fn dispatch_rclone_and_alist_refresh(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    rclone_hints: &[RcloneRefreshHint],
    alist_refresh_paths: &[(String, bool)],
    sync_barrier: bool,
    ctrl: Option<&JobControl>,
) -> Result<()> {
    if ctrl.is_some_and(|c| c.is_cancelled()) {
        bail!("任务已取消");
    }
    let rclone_fut = async {
        let rc_report = coord
            .dispatcher
            .notify_rclone_report_with_control(
                &cfg.rclone_shared_mappings,
                &cfg.rclone_targets,
                rclone_hints,
                sync_barrier,
                ctrl,
            )
            .await;
        let did_rclone = !rc_report.is_empty();
        for (is_failure, msg) in rc_report.into_classified_logs() {
            let level = if is_failure { "WARN" } else { "INFO" };
            coord.emit_log(level, "Rclone", msg);
        }
        if sync_barrier && did_rclone && cfg.server.rclone_wait_seconds > 0 {
            sleep_cancellable(
                Duration::from_secs(cfg.server.rclone_wait_seconds.min(120)),
                ctrl,
            )
            .await?;
        }
        Ok::<(), anyhow::Error>(())
    };
    let alist_fut = async {
        let alist_report = coord
            .dispatcher
            .notify_alist_report_with_control(&cfg.alist_targets, alist_refresh_paths, ctrl)
            .await;
        for (is_failure, msg) in alist_report.into_classified_logs() {
            let level = if is_failure { "WARN" } else { "INFO" };
            coord.emit_log(level, "Alist", msg);
        }
    };
    if let Some(c) = ctrl {
        tokio::select! {
            biased;
            _ = c.cancelled() => bail!("任务已取消"),
            (rclone_res, ()) = async { tokio::join!(rclone_fut, alist_fut) } => {
                rclone_res?;
            }
        }
    } else {
        let (rclone_res, ()) = tokio::join!(rclone_fut, alist_fut);
        rclone_res?;
    }
    Ok(())
}

pub(super) async fn reconcile_bulk_shared_drive_mutation(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    trigger_source: &str,
    mutated_count: usize,
) -> Result<ReconcileOutcome> {
    coord.emit_log(
        "INFO",
        trigger_source,
        format!(
            "网盘 '{}' 本次文件管理操作产生 {} 项云端变更，自动并发刷新目录树并对账本地任务后再推进游标...",
            drive.drive_name, mutated_count
        ),
    );
    let outcome = coord
        .pull_drive_full_tree_two_phase_with_control(
            &drive.drive_id,
            None,
            false,
            true,
            false,
            None,
        )
        .await?
        .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;
    let cfg = coord.db.load_config()?;
    let tasks: Vec<SyncTask> = coord
        .db
        .list_tasks()
        .await?
        .into_iter()
        .filter(|t| t.enabled && t.drive_id == drive.drive_id)
        .collect();
    let (reconcile_all_ok, reports, pending_downstream) = coord
        .reconcile_tasks_after_tree_rebuild(&drive.drive_id, outcome, tasks.clone(), &cfg, None)
        .await?;
    if !pending_downstream.is_empty() {
        dispatch_pending_downstream(coord, pending_downstream).await;
    }
    if !reconcile_all_ok {
        let mut failed_details: Vec<String> = Vec::new();
        let reported_ids: HashSet<&str> = reports.iter().map(|r| r.task_id.as_str()).collect();
        for task in &tasks {
            if !reported_ids.contains(task.id.as_str()) {
                failed_details.push(format!("任务 '{}' 对账失败", task.name));
            }
        }
        for rep in &reports {
            if !rep.errors.is_empty() {
                failed_details.push(format!(
                    "任务 '{}' 存在 {} 项错误: {}",
                    rep.task_name,
                    rep.errors.len(),
                    rep.errors.join("; ")
                ));
            }
        }
        if failed_details.is_empty() {
            bail!(
                "网盘 '{}' 批量目录树重建后部分任务对账失败",
                drive.drive_name
            );
        }
        bail!(
            "网盘 '{}' 批量目录树重建后 {} 个任务对账失败: {}",
            drive.drive_name,
            failed_details.len(),
            failed_details.join(" | ")
        );
    }
    Ok(ReconcileOutcome::Committed)
}

pub(super) async fn handle_incremental_backlog_overflow(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    drive_name: &str,
    overflow_err: &anyhow::Error,
) -> Result<Vec<SyncExecutionStats>> {
    coord.emit_log(
        "WARN",
        ctx.trigger_source,
        format!(
            "网盘 '{}' 待追平云端变更超过 20,000 条（{}），自动切换为多流并发重建目录树以快速推进游标...",
            drive_name, overflow_err
        ),
    );
    if let Some(jid) = ctx.inc_job_id {
        coord.update_job_progress(
            jid,
            "待追平变更超 2 万条，切换为多流并发重建目录树...".to_string(),
            0,
            None,
        );
    }
    let outcome = coord
        .pull_drive_full_tree_two_phase_with_control(
            ctx.drive_id,
            ctx.inc_job_id,
            false,
            true,
            false,
            ctx.ctrl_ref(),
        )
        .await?
        .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;

    if let Some(jid) = ctx.inc_job_id {
        coord.update_job_progress(
            jid,
            format!("目录树重建完成，正在对账 {} 个任务...", ctx.tasks.len()),
            0,
            None,
        );
    }

    let (_, reconciled, pending_downstream) = coord
        .reconcile_tasks_after_tree_rebuild(
            ctx.drive_id,
            outcome,
            ctx.tasks.to_vec(),
            ctx.cfg,
            ctx.ctrl_ref(),
        )
        .await?;

    if !pending_downstream.is_empty() {
        dispatch_pending_downstream(coord, pending_downstream).await;
    }
    Ok(reconciled)
}
