use super::super::super::incremental::PendingTaskDownstream;
use super::super::super::SyncCoordinator;
use super::super::state::TaskApplyPlan;
use crate::models::{AppConfig, DownstreamChangeEvent, DriveRecord, SyncExecutionStats, SyncTask};
use anyhow::{anyhow, Result};

pub(super) async fn append_created_or_moved_dir_events(plan: &mut TaskApplyPlan) -> Result<()> {
    let created_or_moved_dirs = std::mem::take(&mut plan.created_or_moved_dirs);
    if created_or_moved_dirs.is_empty() {
        return Ok(());
    }
    let existing_dirs = tokio::task::spawn_blocking(move || {
        created_or_moved_dirs
            .into_iter()
            .filter(|(local_dir, _)| local_dir.exists())
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|e| anyhow!("检查目录状态任务异常: {}", e))?;
    for (local_dir, cloud_dir) in existing_dirs {
        plan.downstream_events.push(DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "folder".into(),
            is_dir: true,
            cloud_rel_path: cloud_dir,
            local_path: local_dir.to_string_lossy().to_string(),
            file_size: 0,
        });
    }
    Ok(())
}

pub(super) async fn build_task_apply_downstream(
    coord: &SyncCoordinator,
    task: &SyncTask,
    drive: &DriveRecord,
    cfg: &AppConfig,
    dry_run: bool,
    stats: &SyncExecutionStats,
    plan: TaskApplyPlan,
) -> Option<PendingTaskDownstream> {
    if dry_run || (plan.downstream_events.is_empty() && plan.extra_broadcasts.is_empty()) {
        return None;
    }
    if !plan.downstream_events.is_empty() {
        coord
            .record_downstream_media_activities(
                task,
                &plan.downstream_events,
                stats.meta_deleted_or_gc,
            )
            .await;
    }
    Some(PendingTaskDownstream {
        cfg: cfg.clone(),
        task_name: task.name.clone(),
        drive_id: drive.drive_id.clone(),
        protected_roots: plan.protected_roots,
        downstream_events: plan.downstream_events,
        broadcast_event: "realtime_strm".into(),
        broadcast_title: "StrmFlow 实时同步播报".into(),
        stats: stats.clone(),
        extra_broadcasts: plan.extra_broadcasts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::incremental::PendingBroadcast;
    use crate::engine::task_apply::test_harness::{
        make_test_coord, make_test_drive, make_test_task,
    };
    use tempfile::TempDir;

    #[tokio::test]
    async fn append_created_or_moved_dir_events_filters_to_existing_directories() {
        let tmp = TempDir::new().unwrap();
        let existing_dir = tmp.path().join("Existing");
        std::fs::create_dir(&existing_dir).unwrap();
        let missing_dir = tmp.path().join("Missing");

        let mut empty_plan = TaskApplyPlan::default();
        append_created_or_moved_dir_events(&mut empty_plan)
            .await
            .unwrap();
        assert!(empty_plan.downstream_events.is_empty());

        let mut plan = TaskApplyPlan::default();
        plan.created_or_moved_dirs
            .push((existing_dir.clone(), "/Movies/Existing".into()));
        plan.created_or_moved_dirs
            .push((missing_dir, "/Movies/Missing".into()));

        append_created_or_moved_dir_events(&mut plan).await.unwrap();
        assert!(plan.created_or_moved_dirs.is_empty());
        assert_eq!(plan.downstream_events.len(), 1);
        assert_eq!(plan.downstream_events[0].action, "create");
        assert_eq!(plan.downstream_events[0].media_kind, "folder");
        assert!(plan.downstream_events[0].is_dir);
        assert_eq!(plan.downstream_events[0].cloud_rel_path, "/Movies/Existing");
    }

    #[tokio::test]
    async fn build_task_apply_downstream_gates_dry_run_empty_and_broadcast_only() {
        let tmp = TempDir::new().unwrap();
        let (db, coord) = make_test_coord(&tmp.path().join("downstream.db"));
        let cfg = db.load_config().unwrap();
        let drive = make_test_drive("drv_ds", "acc_ds", "Movies");
        let task = make_test_task("t_ds", "DownstreamTask", &drive.drive_id, tmp.path());
        let stats = SyncExecutionStats::default();

        // Empty plan returns None.
        assert!(build_task_apply_downstream(
            &coord,
            &task,
            &drive,
            &cfg,
            false,
            &stats,
            TaskApplyPlan::default()
        )
        .await
        .is_none());

        // Dry run returns None even with events.
        let mut dry_plan = TaskApplyPlan::default();
        dry_plan.extra_broadcasts.push(PendingBroadcast {
            event_kind: "circuit_breaker".into(),
            title: "t".into(),
            body: "b".into(),
        });
        assert!(
            build_task_apply_downstream(&coord, &task, &drive, &cfg, true, &stats, dry_plan)
                .await
                .is_none()
        );

        // Broadcast-only plan produces PendingTaskDownstream.
        let mut bcast_plan = TaskApplyPlan::default();
        bcast_plan.extra_broadcasts.push(PendingBroadcast {
            event_kind: "circuit_breaker".into(),
            title: "Alert".into(),
            body: "Body".into(),
        });
        let pd =
            build_task_apply_downstream(&coord, &task, &drive, &cfg, false, &stats, bcast_plan)
                .await
                .expect("broadcast-only plan must produce downstream payload");
        assert_eq!(pd.extra_broadcasts.len(), 1);
        assert!(pd.downstream_events.is_empty());
        assert_eq!(pd.broadcast_event, "realtime_strm");

        // Event-bearing plan records downstream media activities and returns payload.
        let mut ev_plan = TaskApplyPlan::default();
        ev_plan.downstream_events.push(DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Movies/A.mkv".into(),
            local_path: tmp.path().join("A.strm").to_string_lossy().to_string(),
            file_size: 1024,
        });
        let pd = build_task_apply_downstream(&coord, &task, &drive, &cfg, false, &stats, ev_plan)
            .await
            .expect("event-bearing plan must produce downstream payload");
        assert_eq!(pd.downstream_events.len(), 1);
        assert_eq!(pd.task_name, task.name);
        assert_eq!(pd.drive_id, drive.drive_id);

        coord.shutdown_log_writer().await;
    }
}
