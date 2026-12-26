use super::*;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use chrono::Utc;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::Notify;
use uuid::Uuid;

#[derive(Clone)]
struct GatedDriveStubState {
    files_arrived: Arc<Notify>,
    files_proceed: Arc<Notify>,
    patch_arrived: Arc<Notify>,
    patch_proceed: Arc<Notify>,
    file_by_id_arrived: Arc<Notify>,
    file_by_id_proceed: Arc<Notify>,
}

struct GatedDriveFixture {
    coord: SyncCoordinator,
    strm_dir: std::path::PathBuf,
    stub: GatedDriveStubState,
    srv_handle: tokio::task::JoinHandle<()>,
    tmp_dir: std::path::PathBuf,
}

impl GatedDriveFixture {
    async fn start(prefix: &str, drive_id: &str, task_id: &str) -> Self {
        use crate::models::{
            CloudLinkType, DriveRecord, GoogleAccount, GoogleAuthType, MetaConflictPolicy,
            MetaDownloadSource, MetaLocalOnlyPolicy, StrmMode, SyncTask,
        };
        use axum::{
            extract::{Path as AxumPath, State},
            routing::get,
            Json, Router,
        };

        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_wf_{}_{}",
            prefix,
            Uuid::new_v4().simple()
        ));
        let strm_dir = tmp_dir.join("strm");
        std::fs::create_dir_all(&strm_dir).unwrap();

        let stub = GatedDriveStubState {
            files_arrived: Arc::new(Notify::new()),
            files_proceed: Arc::new(Notify::new()),
            patch_arrived: Arc::new(Notify::new()),
            patch_proceed: Arc::new(Notify::new()),
            file_by_id_arrived: Arc::new(Notify::new()),
            file_by_id_proceed: Arc::new(Notify::new()),
        };

        let app = Router::new()
            .route(
                "/drive/v3/changes/startPageToken",
                get(|| async { Json(json!({ "startPageToken": "tok_stub_1" })) }),
            )
            .route(
                "/drive/v3/changes",
                get(|| async { Json(json!({ "changes": [], "newStartPageToken": "tok_stub_1" })) }),
            )
            .route(
                "/drive/v3/files",
                get(|State(st): State<GatedDriveStubState>| async move {
                    st.files_arrived.notify_one();
                    st.files_proceed.notified().await;
                    Json(json!({ "files": [] }))
                }),
            )
            .route(
                "/drive/v3/files/:id",
                get(
                    |State(st): State<GatedDriveStubState>, AxumPath(_id): AxumPath<String>| async move {
                        st.file_by_id_arrived.notify_one();
                        st.file_by_id_proceed.notified().await;
                        "<movie><title>Stub</title></movie>"
                    },
                )
                .patch(
                    |State(st): State<GatedDriveStubState>, AxumPath(id): AxumPath<String>| async move {
                        st.patch_arrived.notify_one();
                        st.patch_proceed.notified().await;
                        Json(json!({ "id": id }))
                    },
                ),
            )
            .with_state(stub.clone());

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{}", addr);
        let srv_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let gdrive = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
        let acc_id = format!("acc_{}", drive_id);
        gdrive
            .auth()
            .seed_access_token(&acc_id, "mock_wf_lock_token");
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher).with_disk_logging_disabled();

        let acc = GoogleAccount {
            id: acc_id.clone(),
            name: "WfLockAcc".into(),
            email: "wflock@test.local".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(100.0),
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        };
        coord.db.upsert_account(&acc).await.unwrap();

        let drv = DriveRecord {
            drive_id: drive_id.into(),
            account_id: acc_id,
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "manual".into(),
            pull_concurrency: 1,
            pull_stream_cap: 1,
            pull_calibrated_at: None,
            drive_name: "LockDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_stub_1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        };
        coord.db.upsert_drive(&drv).await.unwrap();

        let task = SyncTask {
            id: task_id.into(),
            name: format!("Task-{}", task_id),
            enabled: true,
            drive_id: drive_id.into(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: "fld_movies".into(),
            local_mount_root: String::new(),
            strm_output_dir: strm_dir.to_string_lossy().to_string(),
            folder_mappings: Vec::new(),
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: true,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 1,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Cloud,
            cloud_link_type: CloudLinkType::Alist,
            cloud_base_url: "http://127.0.0.1:5244/d".into(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv,.mp4".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: true,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            max_meta_size_mb: 100,
            oversized_meta_approval_enabled: false,
            conflict_policy: MetaConflictPolicy::CloudOverwrite,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: ".nfo".into(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: false,
            max_delete_count: 50,
            max_delete_ratio: 0.3,
            last_run_at: None,
            last_status: String::new(),
        };
        coord.db.upsert_task(&task).await.unwrap();

        let fixture = Self {
            coord,
            strm_dir,
            stub,
            srv_handle,
            tmp_dir,
        };
        fixture.seed_drive_nodes(drive_id).await;
        fixture
    }

    async fn seed_drive_nodes(&self, drive_id: &str) {
        use crate::models::CloudNode;

        let drv = self.coord.db.get_drive(drive_id).await.unwrap().unwrap();
        let nodes = vec![
            CloudNode {
                id: "fld_movies".into(),
                drive_id: drive_id.into(),
                parent_id: drive_id.into(),
                name: "Movies".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1_700_000_000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "vid_dup_1".into(),
                drive_id: drive_id.into(),
                parent_id: "fld_movies".into(),
                name: "Movie.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 4096,
                md5_checksum: "md5_same".into(),
                modified_time: 1_700_000_000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "vid_dup_2".into(),
                drive_id: drive_id.into(),
                parent_id: "fld_movies".into(),
                name: "Movie.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 4096,
                md5_checksum: "md5_same".into(),
                modified_time: 1_700_000_001,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "meta_1".into(),
                drive_id: drive_id.into(),
                parent_id: "fld_movies".into(),
                name: "Movie.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 35,
                md5_checksum: "md5_nfo".into(),
                modified_time: 1_700_000_000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ];
        self.coord
            .db
            .replace_drive_tree(&drv, &nodes)
            .await
            .unwrap();
    }

    async fn cleanup(self) {
        self.srv_handle.abort();
        self.coord.shutdown_log_writer().await;
        drop(self.coord);
        let _ = std::fs::remove_dir_all(&self.tmp_dir);
    }
}

#[tokio::test]
async fn test_real_drive_pull_tree_cancel_and_timeout_release_maintenance_lock() {
    use super::nodes::execute_single_node;
    use super::template::UpstreamContext;
    use crate::engine::JobControl;

    let drive_id = "real_pull_lock_drv";
    let fx = GatedDriveFixture::start("real_pull_lock", drive_id, "task_pull_unused").await;
    let maint_lock = fx.coord.maintenance_lock_for_drive(drive_id);

    // Mid-flight workflow cancel holds maintenance_lock until pull workers exit, then releases it.
    {
        let wf_ctrl = Arc::new(JobControl::new());
        let node = mk_node(
            "n_pull_cancel",
            "drive_pull_tree",
            "Pull Cancel",
            json!({ "drive_id": drive_id }),
        );
        let handle = tokio::spawn(execute_single_node(
            fx.coord.clone(),
            "RealPullWF".into(),
            "Manual".into(),
            node,
            UpstreamContext::default(),
            Arc::clone(&wf_ctrl),
        ));

        tokio::time::timeout(Duration::from_secs(5), fx.stub.files_arrived.notified())
            .await
            .expect("drive_pull_tree should reach /drive/v3/files gate");
        assert!(
            maint_lock.try_lock().is_err(),
            "drive_pull_tree must hold maintenance_lock while listing files"
        );

        wf_ctrl.cancel();
        fx.stub.files_proceed.notify_one();

        let res = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("cancelled drive_pull_tree must finish teardown")
            .unwrap();
        assert_eq!(res.run.status, "cancelled");
        assert!(maint_lock.try_lock().is_ok());
        assert!(fx.coord.list_active_jobs().is_empty());
    }

    // Opt-in timeout_secs cancels drive_pull_tree cooperatively and releases maintenance_lock.
    {
        let wf_ctrl = Arc::new(JobControl::new());
        let node = mk_node(
            "n_pull_timeout",
            "drive_pull_tree",
            "Pull Timeout",
            json!({ "drive_id": drive_id, "timeout_secs": 0.25 }),
        );
        let handle = tokio::spawn(execute_single_node(
            fx.coord.clone(),
            "RealPullTimeoutWF".into(),
            "Manual".into(),
            node,
            UpstreamContext::default(),
            wf_ctrl,
        ));

        tokio::time::timeout(Duration::from_secs(5), fx.stub.files_arrived.notified())
            .await
            .expect("timed-out drive_pull_tree should reach /drive/v3/files gate");
        assert!(maint_lock.try_lock().is_err());

        let res = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("timed-out drive_pull_tree must exit cooperatively")
            .unwrap();
        fx.stub.files_proceed.notify_one();
        assert_eq!(res.run.status, "failed");
        assert!(
            res.run.error.as_deref().unwrap_or("").contains("超时"),
            "expected timeout error, got {:?}",
            res.run.error
        );
        assert!(maint_lock.try_lock().is_ok());
        assert!(fx.coord.list_active_jobs().is_empty());
    }

    // Pre-lock wait on a held maintenance_lock cancels promptly.
    {
        let _held_guard = maint_lock.lock().await;
        let wf_ctrl = Arc::new(JobControl::new());
        let node = mk_node(
            "n_pull_prelock",
            "drive_pull_tree",
            "Pull Prelock",
            json!({ "drive_id": drive_id }),
        );
        let handle = tokio::spawn(execute_single_node(
            fx.coord.clone(),
            "RealPullPrelockWF".into(),
            "Manual".into(),
            node,
            UpstreamContext::default(),
            Arc::clone(&wf_ctrl),
        ));

        tokio::task::yield_now().await;
        wf_ctrl.cancel();

        let res = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("drive_pull_tree waiting on maint_lock must cancel promptly")
            .unwrap();
        assert_eq!(res.run.status, "cancelled");
        assert!(fx.coord.list_active_jobs().is_empty());
    }

    fx.cleanup().await;
}

#[tokio::test]
async fn test_real_drive_dedupe_cancel_and_timeout_preserve_and_release_maintenance_lock() {
    use super::nodes::execute_single_node;
    use super::template::UpstreamContext;
    use crate::engine::JobControl;

    let drive_id = "real_dedupe_lock_drv";
    let fx = GatedDriveFixture::start("real_dedupe_lock", drive_id, "task_dedupe_unused").await;
    let maint_lock = fx.coord.maintenance_lock_for_drive(drive_id);

    // Workflow cancel must not drop drive_dedupe mid-flight while PATCH worker is still running.
    {
        let wf_ctrl = Arc::new(JobControl::new());
        let node = mk_node(
            "n_dedupe_cancel",
            "drive_dedupe",
            "Dedupe Cancel",
            json!({ "drive_id": drive_id, "dry_run": false, "concurrency": 1 }),
        );
        let handle = tokio::spawn(execute_single_node(
            fx.coord.clone(),
            "RealDedupeWF".into(),
            "Manual".into(),
            node,
            UpstreamContext::default(),
            Arc::clone(&wf_ctrl),
        ));

        tokio::time::timeout(Duration::from_secs(5), fx.stub.patch_arrived.notified())
            .await
            .expect("drive_dedupe should reach PATCH gate");
        assert!(maint_lock.try_lock().is_err());

        wf_ctrl.cancel();
        for _ in 0..4 {
            tokio::task::yield_now().await;
        }
        assert!(
            maint_lock.try_lock().is_err(),
            "maintenance_lock must stay held until drive_dedupe worker finishes teardown"
        );

        fx.stub.patch_proceed.notify_one();
        let res = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("cancelled drive_dedupe must finish after gate release")
            .unwrap();
        assert_eq!(res.run.status, "cancelled");
        assert!(maint_lock.try_lock().is_ok());
        assert!(fx.coord.list_active_jobs().is_empty());
    }

    // Re-seed duplicate files and verify timeout_secs preserves maintenance_lock until teardown.
    fx.seed_drive_nodes(drive_id).await;
    {
        let wf_ctrl = Arc::new(JobControl::new());
        let node = mk_node(
            "n_dedupe_timeout",
            "drive_dedupe",
            "Dedupe Timeout",
            json!({
                "drive_id": drive_id,
                "dry_run": false,
                "concurrency": 1,
                "timeout_secs": 0.25
            }),
        );
        let handle = tokio::spawn(execute_single_node(
            fx.coord.clone(),
            "RealDedupeTimeoutWF".into(),
            "Manual".into(),
            node,
            UpstreamContext::default(),
            wf_ctrl,
        ));

        tokio::time::timeout(Duration::from_secs(5), fx.stub.patch_arrived.notified())
            .await
            .expect("timed-out drive_dedupe should reach PATCH gate");
        assert!(maint_lock.try_lock().is_err());

        // Wait until the timeout cancels the linked drive_dedupe job before releasing the gate.
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let job_id = fx
                    .coord
                    .list_active_jobs()
                    .into_iter()
                    .find(|j| j.kind == "drive_dedupe")
                    .map(|j| j.id);
                if let Some(jid) = job_id {
                    if fx
                        .coord
                        .get_job_control(&jid)
                        .is_some_and(|c| c.is_cancelled())
                    {
                        break;
                    }
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("timeout_secs should cooperatively cancel the linked drive_dedupe job");

        assert!(
            maint_lock.try_lock().is_err(),
            "maintenance_lock must stay held during cooperative timeout teardown"
        );

        fx.stub.patch_proceed.notify_one();
        let res = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("timed-out drive_dedupe must finish after gate release")
            .unwrap();
        assert_eq!(res.run.status, "failed");
        assert!(
            res.run.error.as_deref().unwrap_or("").contains("超时"),
            "expected timeout error, got {:?}",
            res.run.error
        );
        assert!(maint_lock.try_lock().is_ok());
        assert!(fx.coord.list_active_jobs().is_empty());
    }

    fx.cleanup().await;
}

#[tokio::test]
async fn test_real_task_sync_cancel_and_timeout_release_strm_dir_locks() {
    use super::nodes::execute_single_node;
    use super::template::UpstreamContext;
    use crate::engine::JobControl;
    use futures::FutureExt;

    let drive_id = "real_task_lock_drv";
    let task_id = "real_task_lock_t1";
    let fx = GatedDriveFixture::start("real_task_lock", drive_id, task_id).await;
    let strm_roots = vec![fx.strm_dir.clone()];

    // Pre-lock cancel and timeout while strm_dir_locks is held by another operation.
    {
        let held_fs = fx
            .coord
            .lock_for_strm_dirs_cancellable(&strm_roots, None)
            .await
            .unwrap();

        let wf_ctrl = Arc::new(JobControl::new());
        let cancel_node = mk_node(
            "n_task_prelock_cancel",
            "task_sync",
            "Task Prelock Cancel",
            json!({ "task_id": task_id, "mode": "full_tree", "dry_run": false }),
        );
        let handle = tokio::spawn(execute_single_node(
            fx.coord.clone(),
            "RealTaskPrelockWF".into(),
            "Manual".into(),
            cancel_node,
            UpstreamContext::default(),
            Arc::clone(&wf_ctrl),
        ));
        tokio::task::yield_now().await;
        wf_ctrl.cancel();
        let res = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("task_sync waiting on strm_dir_locks must cancel promptly")
            .unwrap();
        assert_eq!(res.run.status, "cancelled");
        assert!(fx.coord.list_active_jobs().is_empty());

        let timeout_node = mk_node(
            "n_task_prelock_timeout",
            "task_sync",
            "Task Prelock Timeout",
            json!({
                "task_id": task_id,
                "mode": "full_tree",
                "dry_run": false,
                "timeout_secs": 0.05
            }),
        );
        let res_to = tokio::time::timeout(
            Duration::from_secs(5),
            execute_single_node(
                fx.coord.clone(),
                "RealTaskPrelockTimeoutWF".into(),
                "Manual".into(),
                timeout_node,
                UpstreamContext::default(),
                Arc::new(JobControl::new()),
            ),
        )
        .await
        .expect("task_sync waiting on strm_dir_locks must time out cleanly");
        assert_eq!(res_to.run.status, "failed");
        assert!(res_to.run.error.as_deref().unwrap_or("").contains("超时"));
        assert!(fx.coord.list_active_jobs().is_empty());
        drop(held_fs);
    }

    // Mid-flight cancel during Drive API metadata download exits cleanly and leaves strm_dir_locks free.
    {
        let wf_ctrl = Arc::new(JobControl::new());
        let node = mk_node(
            "n_task_mid_cancel",
            "task_sync",
            "Task Mid Cancel",
            json!({ "task_id": task_id, "mode": "full_tree", "dry_run": false }),
        );
        let handle = tokio::spawn(execute_single_node(
            fx.coord.clone(),
            "RealTaskMidCancelWF".into(),
            "Manual".into(),
            node,
            UpstreamContext::default(),
            Arc::clone(&wf_ctrl),
        ));

        tokio::time::timeout(
            Duration::from_secs(5),
            fx.stub.file_by_id_arrived.notified(),
        )
        .await
        .expect("task_sync should reach metadata download gate");
        wf_ctrl.cancel();
        fx.stub.file_by_id_proceed.notify_one();

        let res = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("cancelled task_sync must exit cooperatively")
            .unwrap();
        assert_eq!(res.run.status, "cancelled");
        assert!(fx.coord.list_active_jobs().is_empty());
        let immediate_guard = fx
            .coord
            .lock_for_strm_dirs_cancellable(&strm_roots, None)
            .now_or_never();
        assert!(
            immediate_guard.is_some(),
            "strm_dir_locks must be released after task_sync cancellation"
        );
    }

    // Mid-flight timeout_secs during metadata download exits cleanly and releases strm_dir_locks.
    {
        let _ = std::fs::remove_file(fx.strm_dir.join("Movie.nfo"));
        let node = mk_node(
            "n_task_mid_timeout",
            "task_sync",
            "Task Mid Timeout",
            json!({
                "task_id": task_id,
                "mode": "full_tree",
                "dry_run": false,
                "timeout_secs": 0.25
            }),
        );
        let handle = tokio::spawn(execute_single_node(
            fx.coord.clone(),
            "RealTaskMidTimeoutWF".into(),
            "Manual".into(),
            node,
            UpstreamContext::default(),
            Arc::new(JobControl::new()),
        ));

        tokio::time::timeout(
            Duration::from_secs(5),
            fx.stub.file_by_id_arrived.notified(),
        )
        .await
        .expect("timed-out task_sync should reach metadata download gate");

        let res = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("timed-out task_sync must exit cooperatively")
            .unwrap();
        fx.stub.file_by_id_proceed.notify_one();
        assert_eq!(res.run.status, "failed");
        assert!(
            res.run.error.as_deref().unwrap_or("").contains("超时"),
            "expected timeout error, got {:?}",
            res.run.error
        );
        assert!(fx.coord.list_active_jobs().is_empty());
        let immediate_guard = fx
            .coord
            .lock_for_strm_dirs_cancellable(&strm_roots, None)
            .now_or_never();
        assert!(
            immediate_guard.is_some(),
            "strm_dir_locks must be released after task_sync timeout"
        );
    }

    fx.cleanup().await;
}
