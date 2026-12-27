use super::refresh::dispatch_rclone_and_alist_refresh;
use crate::engine::incremental::StagedIncrementalWindow;
use crate::engine::SyncCoordinator;
use crate::integrations::optimize_downstream_events;
use crate::job_control::JobControl;
use crate::models::*;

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
pub(in crate::engine::incremental) async fn dispatch_pending_downstream(
    coord: &SyncCoordinator,
    items: Vec<PendingTaskDownstream>,
) {
    for item in items {
        if coord.is_shutting_down() {
            break;
        }
        for alert in item.extra_broadcasts {
            if coord.is_shutting_down() {
                break;
            }
            let report = coord
                .dispatcher
                .broadcast_notification_report(
                    &item.cfg,
                    &coord.gdrive.get_client(),
                    &alert.event_kind,
                    &alert.title,
                    &alert.body,
                )
                .await;
            for (is_failure, msg) in report.into_classified_logs() {
                if is_failure {
                    tracing::warn!(
                        event_kind = %alert.event_kind,
                        detail = %msg,
                        "Failed to dispatch extra broadcast notification"
                    );
                }
            }
        }
        if coord.is_shutting_down() {
            break;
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

pub(in crate::engine::incremental) async fn dispatch_post_commit_incremental_notifications(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    window: &StagedIncrementalWindow,
    pending_downstream: Vec<PendingTaskDownstream>,
    ctrl: Option<&JobControl>,
) {
    if window.deferred_rclone_alist {
        if let Err(err) = dispatch_rclone_and_alist_refresh(
            coord,
            cfg,
            &window.rclone_hints,
            &window.alist_refresh_paths,
            false,
            ctrl,
        )
        .await
        {
            tracing::warn!(
                drive_id = %window.drive.drive_id,
                error = %err,
                "Deferred Rclone/Alist refresh failed or was cancelled"
            );
        }
    }
    if !pending_downstream.is_empty() {
        dispatch_pending_downstream(coord, pending_downstream).await;
    }
}

pub(in crate::engine::incremental) fn emit_incremental_completion_events(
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
    let total_created: usize = all_reports
        .iter()
        .fold(0usize, |acc, r| acc.saturating_add(r.strm_created));
    let total_deleted: usize = all_reports
        .iter()
        .fold(0usize, |acc, r| acc.saturating_add(r.strm_deleted));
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
