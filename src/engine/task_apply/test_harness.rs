use super::super::incremental::PendingTaskDownstream;
use super::super::overlay::{IncrementalApplySnapshot, StagedTreeOverlay};
use super::super::pool::ResolvedReadPool;
use super::super::SyncCoordinator;
use super::state::{TaskApplyTestReq, TaskDeferredTransferCtx};
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::Result;
use chrono::Utc;
use std::path::Path;
use std::sync::Arc;

pub(super) fn make_test_coord(db_path: &Path) -> (Database, SyncCoordinator) {
    let db = Database::open(db_path).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 5.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    (db, coord)
}

pub(super) fn make_test_coord_with_shutdown(
    db_path: &Path,
) -> (Database, SyncCoordinator, tokio::sync::watch::Sender<bool>) {
    let db = Database::open(db_path).unwrap();
    let (tx, rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 5.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(rx)
    .with_shutdown_tx(tx.clone());
    (db, coord, tx)
}

pub(super) fn make_test_drive(drive_id: &str, account_id: &str, drive_name: &str) -> DriveRecord {
    DriveRecord {
        drive_id: drive_id.into(),
        account_id: account_id.into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: drive_name.into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    }
}

pub(super) fn make_test_task(id: &str, name: &str, drive_id: &str, strm_root: &Path) -> SyncTask {
    SyncTask {
        id: id.into(),
        name: name.into(),
        enabled: true,
        drive_id: drive_id.into(),
        cloud_monitor_path: "/Movies".into(),
        cloud_monitor_folder_id: drive_id.into(),
        local_mount_root: String::new(),
        strm_output_dir: strm_root.to_string_lossy().to_string(),
        folder_mappings: vec![],
        num_threads: 2,
        meta_download_cap: 2,
        meta_upload_streams: 1,
        meta_upload_cap: 1,
        strm_mode: StrmMode::Cloud,
        cloud_link_type: CloudLinkType::Custom,
        cloud_base_url: "https://example.com".into(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: false,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: String::new(),
        enable_paired_orphan_gc: false,
        protect_subtitles_on_delete: false,
        clean_empty_folders: false,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: false,
        max_delete_count: 10,
        max_delete_ratio: 0.99,
        ..Default::default()
    }
}

pub(super) fn make_test_account(id: &str, read_only_lock: bool) -> GoogleAccount {
    GoogleAccount {
        id: id.into(),
        name: format!("Account {id}"),
        email: format!("{id}@example.invalid"),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rtok".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock,
        oauth_scopes: String::new(),
        created_at: Utc::now(),
    }
}

pub(super) fn make_test_node(
    id: &str,
    drive_id: &str,
    parent_id: &str,
    name: &str,
    is_dir: bool,
    size: i64,
    md5: &str,
) -> CloudNode {
    CloudNode {
        id: id.into(),
        drive_id: drive_id.into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".into()
        } else {
            "application/octet-stream".into()
        },
        is_dir,
        size,
        md5_checksum: md5.into(),
        modified_time: 100,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

impl SyncCoordinator {
    pub(in crate::engine) async fn apply_changes_to_task(
        &self,
        req: TaskApplyTestReq<'_>,
        overlay: &StagedTreeOverlay,
    ) -> Result<(SyncExecutionStats, Option<PendingTaskDownstream>)> {
        let mut cached_read_pool: Option<ResolvedReadPool> = None;
        let overlay = Arc::new(overlay.clone());
        let (stats, pd, maybe_batch, uploaded_nodes) = self
            .apply_changes_to_task_with_pool(req, &overlay, &mut cached_read_pool)
            .await?;
        if maybe_batch.is_some() || !uploaded_nodes.is_empty() {
            self.db
                .run_blocking_write(move |db| {
                    if let Some(batch) = maybe_batch {
                        db.save_pending_approval(&batch)?;
                    }
                    for up_node in uploaded_nodes {
                        let _ = db.upsert_node(&up_node);
                    }
                    Ok(())
                })
                .await?;
        }
        Ok((stats, pd))
    }

    pub(in crate::engine) async fn apply_changes_to_task_with_pool(
        &self,
        req: TaskApplyTestReq<'_>,
        overlay: &Arc<StagedTreeOverlay>,
        cached_read_pool: &mut Option<ResolvedReadPool>,
    ) -> Result<(
        SyncExecutionStats,
        Option<PendingTaskDownstream>,
        Option<PendingApprovalBatch>,
        Vec<CloudNode>,
    )> {
        let drive_id_owned = req.drive.drive_id.clone();
        let changes_owned = req.changes.to_vec();
        let overlay_owned = Arc::clone(overlay);
        let apply_snapshot = self
            .db
            .run_blocking(move |bdb| {
                Ok(Self::build_incremental_apply_snapshot(
                    &bdb,
                    &drive_id_owned,
                    &changes_owned,
                    &overlay_owned,
                ))
            })
            .await?;
        self.apply_changes_to_task_with_pool_snapshot(
            req,
            &apply_snapshot,
            cached_read_pool,
            None,
            None,
        )
        .await
    }

    pub(in crate::engine) async fn apply_changes_to_task_with_pool_snapshot(
        &self,
        req: TaskApplyTestReq<'_>,
        apply_snapshot: &IncrementalApplySnapshot,
        cached_read_pool: &mut Option<ResolvedReadPool>,
        job_id: Option<&str>,
        task_ctrl: Option<&Arc<JobControl>>,
    ) -> Result<(
        SyncExecutionStats,
        Option<PendingTaskDownstream>,
        Option<PendingApprovalBatch>,
        Vec<CloudNode>,
    )> {
        let planned = self
            .plan_task_local_changes_snapshot(
                req.task,
                req.drive,
                req.changes,
                apply_snapshot,
                req.mode_label,
                req.dry_run,
            )
            .await?;
        let (prepared, approval_batches, uploaded_nodes) = self
            .run_task_pre_commit_transfers(
                TaskDeferredTransferCtx {
                    task: req.task,
                    acc: req.acc,
                    drive: req.drive,
                    dry_run: req.dry_run,
                    lock_roots: None,
                    job_id,
                    task_ctrl,
                },
                planned,
                cached_read_pool,
            )
            .await?;
        let (stats, pending_downstream, actual_net_deletes, approval_telemetry) = self
            .apply_committed_task_local_changes(
                req.task,
                req.drive,
                req.cfg,
                req.dry_run,
                false,
                prepared,
            )
            .await?;
        if let Some(telemetry) = approval_telemetry {
            self.emit_deferred_approval_telemetry(&[telemetry]);
        }
        if !req.dry_run && actual_net_deletes > 0 {
            self.record_task_deletes(&req.task.id, actual_net_deletes)
                .await?;
        }
        Ok((
            stats,
            pending_downstream,
            approval_batches.into_iter().next(),
            uploaded_nodes,
        ))
    }
}
