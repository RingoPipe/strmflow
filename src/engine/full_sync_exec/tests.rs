use super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::metadata_transfer::UploadPreloadBudget;
use crate::strm::ScopedRootValidator;
use chrono::Utc;
use uuid::Uuid;

impl SyncCoordinator {
    async fn scan_orphan_files(
        &self,
        task: &SyncTask,
        rules: &FullSyncRules,
        task_ctrl: &Arc<JobControl>,
        state: &mut FullSyncRunState,
    ) -> Result<OrphanScanResult> {
        orphan::scan_orphan_files(self, task, rules, task_ctrl, state).await
    }

    async fn execute_or_guard_orphan_strms(
        &self,
        task: &SyncTask,
        ctx: &FullSyncRunCtx<'_>,
        expected_strm_count: usize,
        stale_strms: Vec<(PathBuf, PathBuf)>,
        state: &mut FullSyncRunState,
    ) -> Result<Option<(PendingApprovalBatch, crate::engine::CircuitBreakerReason)>> {
        orphan::execute_or_guard_orphan_strms(
            self,
            task,
            ctx,
            expected_strm_count,
            stale_strms,
            state,
        )
        .await
    }

    async fn reconcile_local_only_metadata(
        &self,
        task: &SyncTask,
        ctx: &FullSyncRunCtx<'_>,
        snapshot: &FullSyncSnapshot,
        local_only_metas: Vec<LocalOnlyMetaItem>,
        pending_approval: &mut Option<(PendingApprovalBatch, crate::engine::CircuitBreakerReason)>,
        state: &mut FullSyncRunState,
    ) -> Result<()> {
        local_meta::reconcile_local_only_metadata(
            self,
            task,
            ctx,
            snapshot,
            local_only_metas,
            pending_approval,
            state,
        )
        .await
    }
}

fn make_orphan_test_task(strm_root: &Path) -> SyncTask {
    SyncTask {
        id: format!("orphan_task_{}", Uuid::new_v4().simple()),
        name: "OrphanScanTask".into(),
        enabled: true,
        drive_id: String::new(),
        cloud_monitor_path: "/MediaDrive".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: String::new(),
        strm_output_dir: strm_root.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: true,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 0,
        num_threads: 0,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Local,
        cloud_link_type: CloudLinkType::Alist,
        cloud_base_url: String::new(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo,.jpg".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::CloudOverwrite,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: ".nfo".into(),
        enable_paired_orphan_gc: false,
        protect_subtitles_on_delete: true,
        clean_empty_folders: false,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 100,
        max_delete_ratio: 0.40,
        last_run_at: None,
        last_status: String::new(),
    }
}

fn make_run_state(
    strm_root: &Path,
    expected_strm_paths: PathLookupSet,
    expected_meta_paths: PathLookupSet,
) -> FullSyncRunState {
    FullSyncRunState {
        stats: SyncExecutionStats::default(),
        was_cancelled: false,
        scanned_entries_total: 0,
        last_progress_report: Instant::now(),
        expected_strm_paths,
        expected_meta_paths,
        downstream_events: Vec::new(),
        extra_broadcasts: Vec::new(),
        scanned_roots: vec![(strm_root.to_path_buf(), "/MediaDrive".into())],
        folder_id_cache: HashMap::new(),
        cached_read_pool: None,
        pending_meta_dls: Vec::new(),
        pending_oversized_meta: Vec::new(),
        pending_overwrite_meta_ups: Vec::new(),
        pending_local_meta_ups: Vec::new(),
        upload_preload_budget: UploadPreloadBudget::default_caps(),
    }
}

#[tokio::test]
async fn test_scan_orphan_files_moves_expected_sets_and_preserves_circuit_breaker_parity() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);
    let ctrl = Arc::new(JobControl::new());

    // Case A: 95 expected STRMs + 55 stale STRMs -> total_existing = 150, ratio = 55/150 = 36.7% < 40%.
    // If expected_strm_count were lost after std::mem::take, total_existing would drop to 55 and falsely trigger.
    let root_a = tmp.path().join("case_a");
    std::fs::create_dir_all(&root_a).unwrap();
    let mut expected_strms_a = PathLookupSet::new();
    for i in 0..95 {
        let p = root_a.join(format!("keep_{:03}.strm", i));
        std::fs::write(&p, b"/mnt/keep.mkv").unwrap();
        expected_strms_a.insert(p);
    }
    for i in 0..55 {
        let p = root_a.join(format!("stale_{:03}.strm", i));
        std::fs::write(&p, b"/mnt/stale.mkv").unwrap();
    }
    let expected_meta_a = root_a.join("keep_000.nfo");
    let local_only_meta_a = root_a.join("extra_local.nfo");
    std::fs::write(&expected_meta_a, b"<movie/>").unwrap();
    std::fs::write(&local_only_meta_a, b"<movie/>").unwrap();
    let mut expected_metas_a = PathLookupSet::new();
    expected_metas_a.insert(expected_meta_a);

    let task_a = make_orphan_test_task(&root_a);
    let rules_a = FullSyncRules::from_task(&task_a);
    let mut state_a = make_run_state(&root_a, expected_strms_a, expected_metas_a);
    let orphans_a = coord
        .scan_orphan_files(&task_a, &rules_a, &ctrl, &mut state_a)
        .await
        .unwrap();

    assert!(
        state_a.expected_strm_paths.is_empty(),
        "expected_strm_paths should be moved out via std::mem::take"
    );
    assert!(
        state_a.expected_meta_paths.is_empty(),
        "expected_meta_paths should be moved out via std::mem::take"
    );
    assert_eq!(orphans_a.expected_strm_count, 95);
    assert_eq!(orphans_a.stale_strms.len(), 55);
    assert_eq!(orphans_a.local_only_metas.len(), 1);
    assert_eq!(orphans_a.local_only_metas[0].local_path, local_only_meta_a);

    let ctx_a = FullSyncRunCtx {
        mode: SyncTriggerMode::FullTree,
        mode_label: "全量树同步",
        friendly_action: "全量同步",
        dry_run: false,
        duplicate_policy: DuplicateStrmPolicy::Skip,
        skip_empty_history: false,
        drive_lock_held: true,
        rules: &rules_a,
        task_job_id: "job-a",
        task_ctrl: &ctrl,
    };
    coord
        .execute_or_guard_orphan_strms(
            &task_a,
            &ctx_a,
            orphans_a.expected_strm_count,
            orphans_a.stale_strms,
            &mut state_a,
        )
        .await
        .unwrap();
    assert!(!state_a.stats.circuit_breaker_triggered);
    assert_eq!(state_a.stats.strm_deleted, 55);

    // Case B: 45 expected STRMs + 55 stale STRMs -> total_existing = 100, ratio = 55/100 = 55% >= 40%.
    // Circuit breaker must trigger and leave all stale STRMs untouched.
    let root_b = tmp.path().join("case_b");
    std::fs::create_dir_all(&root_b).unwrap();
    let mut expected_strms_b = PathLookupSet::new();
    for i in 0..45 {
        let p = root_b.join(format!("keep_{:03}.strm", i));
        std::fs::write(&p, b"/mnt/keep.mkv").unwrap();
        expected_strms_b.insert(p);
    }
    let mut stale_paths_b = Vec::new();
    for i in 0..55 {
        let p = root_b.join(format!("stale_{:03}.strm", i));
        std::fs::write(&p, b"/mnt/stale.mkv").unwrap();
        stale_paths_b.push(p);
    }

    let task_b = make_orphan_test_task(&root_b);
    let rules_b = FullSyncRules::from_task(&task_b);
    let mut state_b = make_run_state(&root_b, expected_strms_b, PathLookupSet::new());
    let orphans_b = coord
        .scan_orphan_files(&task_b, &rules_b, &ctrl, &mut state_b)
        .await
        .unwrap();

    assert!(state_b.expected_strm_paths.is_empty());
    assert_eq!(orphans_b.expected_strm_count, 45);
    assert_eq!(orphans_b.stale_strms.len(), 55);

    let ctx_b = FullSyncRunCtx {
        mode: SyncTriggerMode::FullTree,
        mode_label: "全量树同步",
        friendly_action: "全量同步",
        dry_run: false,
        duplicate_policy: DuplicateStrmPolicy::Skip,
        skip_empty_history: false,
        drive_lock_held: true,
        rules: &rules_b,
        task_job_id: "job-b",
        task_ctrl: &ctrl,
    };
    coord
        .execute_or_guard_orphan_strms(
            &task_b,
            &ctx_b,
            orphans_b.expected_strm_count,
            orphans_b.stale_strms,
            &mut state_b,
        )
        .await
        .unwrap();
    assert!(state_b.stats.circuit_breaker_triggered);
    assert!(state_b.stats.pending_approval_id.is_some());
    assert_eq!(state_b.stats.strm_deleted, 0);
    assert!(stale_paths_b.iter().all(|p| p.exists()));
}

#[tokio::test]
async fn test_oversized_meta_guard_selective_approval_ignore_and_mute() {
    let tmp = tempfile::tempdir().unwrap();
    let mount_root = tmp.path().join("mount");
    let strm_root = tmp.path().join("strm");
    std::fs::create_dir_all(&mount_root).unwrap();
    std::fs::create_dir_all(&strm_root).unwrap();

    std::fs::write(mount_root.join("small.nfo"), b"small-meta").unwrap();
    std::fs::write(mount_root.join("big1.nfo"), vec![b'A'; 2 * 1024 * 1024]).unwrap();
    std::fs::write(mount_root.join("big2.nfo"), vec![b'B'; 3 * 1024 * 1024]).unwrap();

    let data_dir = tmp.path().join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let db = Database::open(&data_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher)
        .with_allowed_local_roots(vec![mount_root.clone(), strm_root.clone()]);

    let mut task = make_orphan_test_task(&strm_root);
    task.id = "task-oversize-1".into();
    task.name = "OversizeTest".into();
    task.strm_mode = StrmMode::Local;
    task.meta_download_source = MetaDownloadSource::LocalMount;
    task.local_mount_root = mount_root.to_string_lossy().to_string();
    task.meta_exts = ".nfo".into();
    task.max_meta_size_mb = 1;
    task.oversized_meta_approval_enabled = true;
    db.upsert_task(&task).await.unwrap();

    let rep = coord
        .run_task_full_sync(&task.id, SyncTriggerMode::FullLocal, false, false)
        .await
        .unwrap();
    assert_eq!(rep.meta_downloaded, 1);
    assert_eq!(rep.meta_oversize_skipped, 2);
    assert_eq!(rep.oversized_meta_items.len(), 2);
    assert!(strm_root.join("small.nfo").exists());
    assert!(!strm_root.join("big1.nfo").exists());
    assert!(!strm_root.join("big2.nfo").exists());

    let approvals = db.list_pending_approvals().await.unwrap();
    assert_eq!(approvals.len(), 1);
    let batch = &approvals[0];
    assert_eq!(batch.kind, ApprovalBatchKind::OversizedMeta);
    assert_eq!(batch.oversized_meta_items.len(), 2);

    let big1_key = batch
        .oversized_meta_items
        .iter()
        .find(|i| i.rel_path == "big1.nfo")
        .expect("big1.nfo item should exist")
        .item_key
        .clone();
    let approved = coord
        .approve_pending_batch_with_selection(&batch.id, Some(vec![big1_key]))
        .await
        .unwrap();
    assert_eq!(approved.meta_downloaded, 1);
    assert_eq!(approved.meta_oversize_skipped, 1);
    assert!(strm_root.join("big1.nfo").exists());
    assert!(!strm_root.join("big2.nfo").exists());
    assert!(db.list_pending_approvals().await.unwrap().is_empty());

    // Re-run: big1.nfo is preserved (not orphan-deleted!), big2.nfo is still skipped
    // and does NOT re-create a pending approval batch.
    let rep2 = coord
        .run_task_full_sync(&task.id, SyncTriggerMode::FullLocal, false, false)
        .await
        .unwrap();
    assert_eq!(rep2.meta_oversize_skipped, 1);
    assert!(strm_root.join("big1.nfo").exists());
    assert!(db.list_pending_approvals().await.unwrap().is_empty());

    // Add a brand-new oversized file big3.nfo -> creates a fresh batch, then mute it
    std::fs::write(mount_root.join("big3.nfo"), vec![b'C'; 2 * 1024 * 1024]).unwrap();
    let rep3 = coord
        .run_task_full_sync(&task.id, SyncTriggerMode::FullLocal, false, false)
        .await
        .unwrap();
    assert_eq!(rep3.meta_oversize_skipped, 2);
    let approvals3 = db.list_pending_approvals().await.unwrap();
    assert_eq!(approvals3.len(), 1);
    assert_eq!(approvals3[0].oversized_meta_items.len(), 1);
    assert_eq!(
        approvals3[0].oversized_meta_items[0].item_key,
        build_full_local_oversized_meta_item_key(&mount_root.to_string_lossy(), "big3.nfo")
    );

    coord
        .reject_pending_batch(&approvals3[0].id, true)
        .await
        .unwrap();
    assert!(db.list_pending_approvals().await.unwrap().is_empty());
    let updated_task = db.get_task(&task.id).await.unwrap().unwrap();
    assert!(!updated_task.oversized_meta_approval_enabled);
}

#[tokio::test]
async fn test_reject_pending_batch_returns_conflict_while_claimed() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let strm_root = tmp.path().join("strm");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&strm_root).unwrap();

    let db = Database::open(&data_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher)
        .with_allowed_local_roots(vec![strm_root.clone()]);

    let mut task = make_orphan_test_task(&strm_root);
    task.id = "task-oversize-conflict".into();
    task.name = "Oversized Conflict Test".into();
    task.oversized_meta_approval_enabled = true;
    db.upsert_task(&task).await.unwrap();

    let oversized_batch = PendingApprovalBatch {
        id: "batch-oversized-conflict".into(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "oversized meta awaiting approval".into(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: vec![PendingOversizedMetaItem {
            item_key: "big.nfo".into(),
            drive_id: task.drive_id.clone(),
            file_id: "file-big-1".into(),
            rel_path: "big.nfo".into(),
            full_cloud_path: "/big.nfo".into(),
            dst_path: strm_root.join("big.nfo").to_string_lossy().to_string(),
            local_mount_root: String::new(),
            use_local_mount: false,
            file_size: 2 * 1024 * 1024,
            limit_mb: 1,
        }],
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&oversized_batch).await.unwrap();

    let delete_batch = PendingApprovalBatch {
        id: "batch-delete-conflict".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "delete circuit breaker awaiting approval".into(),
        breaker_meta: None,
        delete_strm_paths: vec![strm_root.join("movie.strm").to_string_lossy().to_string()],
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&delete_batch).await.unwrap();

    let oversized_guard = coord
        .try_claim_pending_approval(&oversized_batch.id)
        .expect("claim guard for oversized batch");
    let delete_guard = coord
        .try_claim_pending_approval(&delete_batch.id)
        .expect("claim guard for delete batch");

    let oversized_err = coord
        .reject_pending_batch(&oversized_batch.id, true)
        .await
        .expect_err("rejecting claimed oversized batch must fail");
    assert_eq!(
        oversized_err.downcast_ref::<crate::engine::ApprovalBatchInFlightError>(),
        Some(&crate::engine::ApprovalBatchInFlightError::new(
            &oversized_batch.id
        ))
    );

    let delete_err = coord
        .reject_pending_batch(&delete_batch.id, false)
        .await
        .expect_err("rejecting claimed delete batch must fail");
    assert_eq!(
        delete_err.downcast_ref::<crate::engine::ApprovalBatchInFlightError>(),
        Some(&crate::engine::ApprovalBatchInFlightError::new(
            &delete_batch.id
        ))
    );

    assert!(db
        .get_pending_approval(&oversized_batch.id)
        .await
        .unwrap()
        .is_some());
    assert!(db
        .get_pending_approval(&delete_batch.id)
        .await
        .unwrap()
        .is_some());
    assert!(db
        .list_ignored_oversized_meta(&task.id)
        .await
        .unwrap()
        .is_empty());
    assert!(
        db.get_task(&task.id)
            .await
            .unwrap()
            .unwrap()
            .oversized_meta_approval_enabled
    );

    drop(oversized_guard);
    drop(delete_guard);

    coord
        .reject_pending_batch(&oversized_batch.id, true)
        .await
        .unwrap();
    coord
        .reject_pending_batch(&delete_batch.id, false)
        .await
        .unwrap();
    assert!(db.list_pending_approvals().await.unwrap().is_empty());
    assert_eq!(
        db.list_ignored_oversized_meta(&task.id)
            .await
            .unwrap()
            .get("big.nfo"),
        Some(&(2 * 1024 * 1024))
    );
    assert!(
        !db.get_task(&task.id)
            .await
            .unwrap()
            .unwrap()
            .oversized_meta_approval_enabled
    );
}

#[test]
fn test_build_full_local_oversized_meta_item_key_disambiguates_linux_and_windows_mappings() {
    let linux_a = build_full_local_oversized_meta_item_key("/mnt/drive/Movies/", "poster.jpg");
    let linux_b = build_full_local_oversized_meta_item_key("/mnt/drive/TV", "/poster.jpg");
    assert_eq!(linux_a, "/mnt/drive/Movies/poster.jpg");
    assert_eq!(linux_b, "/mnt/drive/TV/poster.jpg");
    assert_ne!(linux_a, linux_b);

    let win_a =
        build_full_local_oversized_meta_item_key(r"\\?\D:\Mount\Movies\", r"Show\poster.jpg");
    let win_b = build_full_local_oversized_meta_item_key(r"D:\Mount\TV", r"\Show\poster.jpg");
    assert_eq!(win_a, "D:/Mount/Movies/Show/poster.jpg");
    assert_eq!(win_b, "D:/Mount/TV/Show/poster.jpg");
    assert_ne!(win_a, win_b);
}

#[tokio::test]
async fn test_full_local_multi_mapping_oversized_meta_produces_distinct_item_keys() {
    let tmp = tempfile::tempdir().unwrap();
    let mount_a = tmp.path().join("mount_movies");
    let mount_b = tmp.path().join("mount_tv");
    let strm_root = tmp.path().join("strm");
    std::fs::create_dir_all(&mount_a).unwrap();
    std::fs::create_dir_all(&mount_b).unwrap();
    std::fs::create_dir_all(&strm_root).unwrap();

    let oversized_payload = vec![b'x'; 2 * 1024 * 1024];
    std::fs::write(mount_a.join("poster.jpg"), &oversized_payload).unwrap();
    std::fs::write(mount_b.join("poster.jpg"), &oversized_payload).unwrap();

    let data_dir = tmp.path().join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let db = crate::db::Database::open(&data_dir.join("test.db")).unwrap();
    let mut task = make_orphan_test_task(&strm_root);
    task.download_missing_meta = true;
    task.meta_download_source = MetaDownloadSource::LocalMount;
    task.meta_exts = ".jpg".into();
    task.max_meta_size_mb = 1;
    task.oversized_meta_approval_enabled = true;
    task.folder_mappings = vec![
        TaskFolderMapping {
            cloud_path: "/Movies".into(),
            strm_sub_dir: "Movies".into(),
            local_mount_path: mount_a.to_string_lossy().to_string(),
            ..Default::default()
        },
        TaskFolderMapping {
            cloud_path: "/TV".into(),
            strm_sub_dir: "TV".into(),
            local_mount_path: mount_b.to_string_lossy().to_string(),
            ..Default::default()
        },
    ];
    db.upsert_task(&task).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_allowed_local_roots(vec![mount_a.clone(), mount_b.clone(), strm_root.clone()]);
    let stats = coord
        .run_task_full_sync_core(
            &task.id,
            SyncTriggerMode::FullLocal,
            false,
            false,
            DuplicateStrmPolicy::default(),
            None,
            true,
            None,
        )
        .await
        .unwrap();
    assert_eq!(stats.meta_oversize_skipped, 2);

    let batches = db.list_pending_approvals().await.unwrap();
    assert_eq!(batches.len(), 1);
    let items = &batches[0].oversized_meta_items;
    assert_eq!(items.len(), 2);
    let keys: HashSet<&str> = items.iter().map(|i| i.item_key.as_str()).collect();
    assert_eq!(keys.len(), 2);
    assert!(keys.contains(
        build_full_local_oversized_meta_item_key(&mount_a.to_string_lossy(), "poster.jpg").as_str()
    ));
    assert!(keys.contains(
        build_full_local_oversized_meta_item_key(&mount_b.to_string_lossy(), "poster.jpg").as_str()
    ));
    coord.shutdown_log_writer().await;
}

#[test]
fn test_scan_orphan_files_blocking_case_modes_verbatim_and_trailing_dots() {
    use crate::path_utils::PathLookupMode;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("library");
    let show_dir = root.join("anime").join("season 1");
    std::fs::create_dir_all(&show_dir).unwrap();

    let live_strm = show_dir.join("ep01.strm");
    let live_meta = show_dir.join("ep01.nfo");
    let trailing_strm = show_dir.join("ep02.strm");
    let orphan_strm = show_dir.join("stale.strm");
    let orphan_meta = show_dir.join("stale.nfo");
    for (p, content) in [
        (&live_strm, b"/mnt/ep01.mkv".as_slice()),
        (&live_meta, b"<episodedetails/>".as_slice()),
        (&trailing_strm, b"/mnt/ep02.mkv".as_slice()),
        (&orphan_strm, b"/mnt/stale.mkv".as_slice()),
        (&orphan_meta, b"<episodedetails/>".as_slice()),
    ] {
        std::fs::write(p, content).unwrap();
    }

    let roots = vec![(root.clone(), "/Drive/Library".to_string())];
    let meta_exts: HashSet<String> = [".nfo".to_string()].into_iter().collect();
    let ctrl = JobControl::new();

    let verbatim_expected_strm = PathBuf::from(format!(
        r"\\?\{}",
        root.join("Anime")
            .join("Season 1")
            .join("EP01.strm")
            .display()
    ));
    let trailing_expected_strm = root.join("Anime. ").join("Season 1").join("EP02.strm ");
    let case_expected_meta = root.join("Anime").join("Season 1").join("EP01.NFO");

    // Windows mode matches case mismatches, verbatim prefixes, and trailing dots/spaces.
    let mut win_strms = PathLookupSet::with_mode(PathLookupMode::WindowsCaseInsensitive);
    win_strms.insert(&verbatim_expected_strm);
    win_strms.insert(&trailing_expected_strm);
    let mut win_metas = PathLookupSet::with_mode(PathLookupMode::WindowsCaseInsensitive);
    win_metas.insert(&case_expected_meta);
    let (win_res, win_cancelled) = SyncCoordinator::scan_orphan_files_blocking(
        &roots, &win_strms, &win_metas, &meta_exts, &ctrl,
    );
    assert!(!win_cancelled);
    assert_eq!(win_res.expected_strm_count, 2);
    assert_eq!(win_res.stale_strms.len(), 1);
    assert_eq!(win_res.stale_strms[0].0, orphan_strm);
    assert_eq!(win_res.local_only_metas.len(), 1);
    assert_eq!(win_res.local_only_metas[0].local_path, orphan_meta);

    // macOS mode matches case mismatches and verbatim prefixes, but keeps trailing dots/spaces distinct.
    let mut mac_strms = PathLookupSet::with_mode(PathLookupMode::CaseInsensitive);
    mac_strms.insert(&verbatim_expected_strm);
    mac_strms.insert(&trailing_expected_strm);
    let mut mac_metas = PathLookupSet::with_mode(PathLookupMode::CaseInsensitive);
    mac_metas.insert(&case_expected_meta);
    let (mac_res, mac_cancelled) = SyncCoordinator::scan_orphan_files_blocking(
        &roots, &mac_strms, &mac_metas, &meta_exts, &ctrl,
    );
    assert!(!mac_cancelled);
    let mac_stale: HashSet<PathBuf> = mac_res.stale_strms.into_iter().map(|(p, _)| p).collect();
    assert_eq!(
        mac_stale,
        [trailing_strm.clone(), orphan_strm.clone()]
            .into_iter()
            .collect()
    );
    assert_eq!(mac_res.local_only_metas.len(), 1);
    assert_eq!(mac_res.local_only_metas[0].local_path, orphan_meta);

    // Linux/Unix mode keeps strict case sensitivity so case-mismatched paths remain orphans.
    let mut unix_strms = PathLookupSet::with_mode(PathLookupMode::CaseSensitive);
    unix_strms.insert(&verbatim_expected_strm);
    unix_strms.insert(&trailing_expected_strm);
    let mut unix_metas = PathLookupSet::with_mode(PathLookupMode::CaseSensitive);
    unix_metas.insert(&case_expected_meta);
    let (unix_res, unix_cancelled) = SyncCoordinator::scan_orphan_files_blocking(
        &roots,
        &unix_strms,
        &unix_metas,
        &meta_exts,
        &ctrl,
    );
    assert!(!unix_cancelled);
    assert_eq!(unix_res.stale_strms.len(), 3);
    assert_eq!(unix_res.local_only_metas.len(), 2);
}

#[test]
fn test_scan_orphan_files_blocking_windows_sanitized_trailing_entries_zero_churn() {
    use crate::path_utils::PathLookupMode;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("win_library");
    std::fs::create_dir_all(&root).unwrap();

    let mut validator = ScopedRootValidator::new(&root).unwrap();
    let strm_rel = "Mission: Impossible/Mr./Title /CON.mkv";
    let meta_rel = "Mission: Impossible/Mr./Title /NUL.nfo";
    let expected_strm = validator
        .target_strm_path_with_mode(strm_rel, true)
        .unwrap();
    let expected_meta = validator.safe_join_with_mode(meta_rel, true).unwrap();

    std::fs::create_dir_all(expected_strm.parent().unwrap()).unwrap();
    std::fs::write(
        &expected_strm,
        b"http://example.com/d/Mission%3A%20Impossible/Mr./Title%20/CON.mkv",
    )
    .unwrap();
    std::fs::write(&expected_meta, b"<movie/>").unwrap();

    let mut expected_strms = PathLookupSet::with_mode(PathLookupMode::WindowsCaseInsensitive);
    expected_strms.insert(&expected_strm);
    let mut expected_metas = PathLookupSet::with_mode(PathLookupMode::WindowsCaseInsensitive);
    expected_metas.insert(&expected_meta);

    let roots = vec![(root.clone(), "/Drive/Library".to_string())];
    let meta_exts: HashSet<String> = [".nfo".to_string()].into_iter().collect();
    let ctrl = JobControl::new();

    // Repeated orphan scans against Windows-sanitized disk entries report zero stale removals.
    for _ in 0..2 {
        let (res, cancelled) = SyncCoordinator::scan_orphan_files_blocking(
            &roots,
            &expected_strms,
            &expected_metas,
            &meta_exts,
            &ctrl,
        );
        assert!(!cancelled);
        assert_eq!(res.expected_strm_count, 1);
        assert!(res.stale_strms.is_empty());
        assert!(res.local_only_metas.is_empty());
    }
}

#[tokio::test]
async fn test_reconcile_local_only_metadata_preload_budget_and_cancellation() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    let root = tmp.path().join("strm_root");
    std::fs::create_dir_all(&root).unwrap();
    let small_nfo = root.join("small.nfo");
    std::fs::write(&small_nfo, b"<movie>ok</movie>").unwrap();
    let large_sup = root.join("large.sup");
    let f = std::fs::File::create(&large_sup).unwrap();
    f.set_len((crate::metadata_transfer::UPLOAD_PRELOAD_MAX_FILE_BYTES + 1024) as u64)
        .unwrap();
    drop(f);

    let mut task = make_orphan_test_task(&root);
    task.local_only_policy = MetaLocalOnlyPolicy::UploadToCloud;
    task.upload_meta_whitelist = ".nfo;.sup".into();
    let rules = FullSyncRules::from_task(&task);
    let snapshot = FullSyncSnapshot {
        maybe_drive: Some(DriveRecord {
            drive_id: "drv_1".into(),
            account_id: "acc_1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "MediaDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 1,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        }),
        maybe_acc: Some(GoogleAccount {
            id: "acc_1".into(),
            name: "TestAcc".into(),
            email: "test@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            oauth_scopes: String::new(),
            created_at: Utc::now(),
        }),
        snapshot_start_page_token: None,
        preloaded_subtrees: Vec::new(),
    };

    let make_local_items = || {
        vec![
            LocalOnlyMetaItem {
                local_path: small_nfo.clone(),
                rel_path: "small.nfo".into(),
                ext: ".nfo".into(),
                cloud_path: "/MediaDrive".into(),
            },
            LocalOnlyMetaItem {
                local_path: large_sup.clone(),
                rel_path: "large.sup".into(),
                ext: ".sup".into(),
                cloud_path: "/MediaDrive".into(),
            },
        ]
    };

    // Small file is preloaded; oversized .sup exceeds per-file cap and falls back to None.
    let ctrl = Arc::new(JobControl::new());
    let ctx = FullSyncRunCtx {
        mode: SyncTriggerMode::FullTree,
        mode_label: "full_tree",
        friendly_action: "test",
        dry_run: false,
        duplicate_policy: DuplicateStrmPolicy::Skip,
        skip_empty_history: true,
        drive_lock_held: false,
        rules: &rules,
        task_job_id: "job_1",
        task_ctrl: &ctrl,
    };
    let mut state = make_run_state(&root, PathLookupSet::new(), PathLookupSet::new());
    state
        .folder_id_cache
        .insert("/MediaDrive".into(), Some("folder_root".into()));
    let mut pending_approval = None;
    coord
        .reconcile_local_only_metadata(
            &task,
            &ctx,
            &snapshot,
            make_local_items(),
            &mut pending_approval,
            &mut state,
        )
        .await
        .unwrap();

    assert!(!state.was_cancelled);
    assert_eq!(state.pending_local_meta_ups.len(), 2);
    let small_up = state
        .pending_local_meta_ups
        .iter()
        .find(|u| u.rel_path == "small.nfo")
        .unwrap();
    assert_eq!(
        small_up.preloaded_bytes.as_deref(),
        Some(b"<movie>ok</movie>".as_slice())
    );
    let large_up = state
        .pending_local_meta_ups
        .iter()
        .find(|u| u.rel_path == "large.sup")
        .unwrap();
    assert!(
        large_up.preloaded_bytes.is_none(),
        "oversized upload file should fall back to preloaded_bytes: None"
    );

    // Pre-cancelled JobControl aborts inside the preload loop without queuing uploads.
    let cancelled_ctrl = Arc::new(JobControl::new());
    cancelled_ctrl.cancel();
    let cancelled_ctx = FullSyncRunCtx {
        task_ctrl: &cancelled_ctrl,
        ..ctx
    };
    let mut cancelled_state = make_run_state(&root, PathLookupSet::new(), PathLookupSet::new());
    cancelled_state
        .folder_id_cache
        .insert("/MediaDrive".into(), Some("folder_root".into()));
    let mut cancelled_approval = None;
    coord
        .reconcile_local_only_metadata(
            &task,
            &cancelled_ctx,
            &snapshot,
            make_local_items(),
            &mut cancelled_approval,
            &mut cancelled_state,
        )
        .await
        .unwrap();

    assert!(cancelled_state.was_cancelled);
    assert!(cancelled_state.pending_local_meta_ups.is_empty());
}
