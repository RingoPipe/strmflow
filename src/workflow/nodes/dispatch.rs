use super::super::template::UpstreamContext;
use super::{control, drive, integrations, media_migrate, triggers, NodeExecOutput};
use crate::engine::{JobControl, SyncCoordinator};
use crate::models::WorkflowNode;
use anyhow::{anyhow, Result};
#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use std::time::Duration;

pub(super) async fn dispatch_node(
    coord: &SyncCoordinator,
    wf_name: &str,
    trigger_source: &str,
    node: &WorkflowNode,
    ctx: &UpstreamContext,
    ctrl: &JobControl,
) -> Result<NodeExecOutput> {
    let cfg = &node.config;
    match node.kind.as_str() {
        "trigger_manual" | "trigger_cron" | "trigger_webhook" | "trigger_event" => {
            triggers::exec_trigger(node)
        }
        "condition" => control::exec_condition(cfg, ctx),
        "delay" => control::exec_delay(cfg, ctx, ctrl).await,
        "merge" => control::exec_merge(ctx),
        "drive_pull_tree" => Box::pin(drive::exec_drive_pull_tree(coord, cfg, ctrl)).await,
        "drive_incremental" => Box::pin(drive::exec_drive_incremental(coord, cfg, ctrl)).await,
        "drive_dedupe" => Box::pin(drive::exec_drive_dedupe(coord, cfg, ctrl)).await,
        "task_sync" => Box::pin(drive::exec_task_sync(coord, cfg, ctrl)).await,
        "media_migrate" => Box::pin(media_migrate::exec_media_migrate(coord, cfg)).await,
        "rclone_refresh" => integrations::exec_rclone_refresh(coord, cfg).await,
        "emby_refresh" => integrations::exec_emby_refresh(coord, cfg).await,
        "notify_message" => {
            integrations::exec_notify_message(coord, wf_name, trigger_source, cfg, ctx).await
        }
        "http_request" => {
            integrations::exec_http_request(coord, wf_name, trigger_source, cfg, ctx).await
        }
        #[cfg(test)]
        "test_panic" => {
            let msg = cfg
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("simulated workflow node panic");
            panic!("{}", msg);
        }
        #[cfg(test)]
        "test_coop_engine" => {
            let drive_id = cfg
                .get("drive_id")
                .and_then(|v| v.as_str())
                .unwrap_or("test_coop_drive");
            let teardown_ms = cfg
                .get("teardown_ms")
                .and_then(|v| v.as_u64())
                .unwrap_or(100);
            let maint_lock = coord.maintenance_lock_for_drive(drive_id);
            let _maint_guard = maint_lock.lock().await;
            let child_ctrl = Arc::new(JobControl::new());
            ctrl.link_child(&child_ctrl);
            let worker_ctrl = Arc::clone(&child_ctrl);
            let worker = tokio::spawn(async move {
                worker_ctrl.cancelled().await;
                tokio::time::sleep(Duration::from_millis(teardown_ms)).await;
            });
            let _ = worker.await;
            drop(_maint_guard);
            Err(anyhow!("cooperative teardown completed"))
        }
        other => Err(anyhow!("不支持的工作流节点类型 '{}'", other)),
    }
}
