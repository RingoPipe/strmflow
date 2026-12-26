use super::super::full_sync::StagedMetaDownloadBatch;
use super::super::overlay::{IncrementalApplySnapshot, ResolvedCloudChange};
use super::deletes::run_blocking_local_deletes;
use super::state::{LocalDeleteConfig, PendingStrmDelete};
use super::strm_stage::record_strm_write_outcome;
use super::test_harness::{make_test_coord, make_test_drive, make_test_node, make_test_task};
use crate::models::*;
use crate::strm::StrmWriteOutcome;
use std::collections::HashSet;
use tempfile::TempDir;

fn make_removed_change(
    file_id: &str,
    drive_id: &str,
    is_dir: bool,
    rel: &str,
    name: &str,
) -> ResolvedCloudChange {
    ResolvedCloudChange {
        file_id: file_id.into(),
        is_dir,
        old_path: Some(format!("/Movies/{rel}")),
        new_path: None,
        old_parent_id: drive_id.into(),
        old_name: name.into(),
        old_md5: String::new(),
        old_size: 1024,
        new_node: None,
        deleted_subtree_files: 0,
    }
}

#[tokio::test]
async fn test_probe_prunes_already_deleted_strms_before_circuit_breaker_on_retry() {
    let tmp = TempDir::new().unwrap();
    let (_db, coord) = make_test_coord(&tmp.path().join("probe_cb.db"));
    let strm_root = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_root).unwrap();
    // Only one of the two planned STRM deletes still exists on disk; the other was already
    // deleted before a deferred retry.
    let existing_strm = strm_root.join("StillHere.strm");
    std::fs::write(&existing_strm, "/mnt/Movies/StillHere.mkv").unwrap();
    for i in 0..10 {
        std::fs::write(strm_root.join(format!("Keep{i}.strm")), "x").unwrap();
    }

    let drive = make_test_drive("drv_probe", "acc_probe", "Movies");
    let mut task = make_test_task("task_probe_cb", "ProbeCB", &drive.drive_id, &strm_root);
    task.circuit_breaker_enabled = true;
    // Threshold is 2: without probing first, 2 deleted cloud nodes would falsely trip
    // the circuit breaker even though only 1 STRM remains on disk.
    task.max_delete_count = 2;

    let changes = vec![
        make_removed_change(
            "f_gone_removed",
            &drive.drive_id,
            false,
            "AlreadyGone.mkv",
            "AlreadyGone.mkv",
        ),
        ResolvedCloudChange {
            file_id: "f_gone_moved".into(),
            is_dir: false,
            old_path: Some("/Movies/AlreadyMovedGone.mkv".into()),
            new_path: Some("/Movies/RenamedTarget.mkv".into()),
            old_parent_id: drive.drive_id.clone(),
            old_name: "AlreadyMovedGone.mkv".into(),
            old_md5: String::new(),
            old_size: 1024,
            new_node: Some(make_test_node(
                "f_gone_moved",
                &drive.drive_id,
                &drive.drive_id,
                "RenamedTarget.mkv",
                false,
                1024,
                "",
            )),
            deleted_subtree_files: 0,
        },
        make_removed_change(
            "f_here",
            &drive.drive_id,
            false,
            "StillHere.mkv",
            "StillHere.mkv",
        ),
    ];

    let planned = coord
        .plan_task_local_changes_snapshot(
            &task,
            &drive,
            &changes,
            &IncrementalApplySnapshot::default(),
            "ManualIncremental",
            false,
        )
        .await
        .unwrap();

    assert!(
        !planned.stats.circuit_breaker_triggered,
        "already-deleted local STRMs (removed or moved) must not count toward delete circuit breaker"
    );
    assert!(planned.deferred_pending_approval.is_none());
    assert_eq!(
        planned.plan.pending_strm_deletes.len(),
        1,
        "only the existing local STRM must remain in pending_strm_deletes"
    );
    assert_eq!(
        planned.plan.pending_strm_deletes[0].local_path,
        existing_strm
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_unprobeable_and_permission_denied_strms_do_not_bypass_circuit_breaker() {
    let tmp = TempDir::new().unwrap();
    let (_db, coord) = make_test_coord(&tmp.path().join("probe_eacces_cb.db"));
    let strm_root = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_root).unwrap();
    let normal_strm = strm_root.join("Normal.strm");
    std::fs::write(&normal_strm, "/mnt/Movies/Normal.mkv").unwrap();
    // Directory at a .strm path fails probe_deletable_file with IsADirectory on all platforms.
    let dir_obstruction_strm = strm_root.join("DirBlocked.strm");
    std::fs::create_dir_all(&dir_obstruction_strm).unwrap();

    #[cfg(unix)]
    let (locked_dir, locked_strm) = {
        use std::os::unix::fs::PermissionsExt;
        let dir = strm_root.join("Locked");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Denied.strm");
        std::fs::write(&file, "/mnt/Movies/Locked/Denied.mkv").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        (dir, file)
    };

    for i in 0..10 {
        std::fs::write(strm_root.join(format!("Keep{i}.strm")), "x").unwrap();
    }

    let drive = make_test_drive("drv_eacces", "acc_eacces", "Movies");
    let expected_count = if cfg!(unix) { 3usize } else { 2usize };
    let changes = {
        let mut list = vec![
            make_removed_change("f_norm", &drive.drive_id, false, "Normal.mkv", "Normal.mkv"),
            make_removed_change(
                "f_dir",
                &drive.drive_id,
                false,
                "DirBlocked.mkv",
                "DirBlocked.mkv",
            ),
        ];
        if cfg!(unix) {
            list.push(make_removed_change(
                "f_denied",
                &drive.drive_id,
                false,
                "Locked/Denied.mkv",
                "Denied.mkv",
            ));
        }
        list
    };

    let mut task = make_test_task("task_eacces_cb", "EaccesCB", &drive.drive_id, &strm_root);
    task.circuit_breaker_enabled = true;
    // Threshold is expected_count - 1 (breaker triggers on > max_delete_count): dropping
    // any PermissionDenied / IsADirectory entry before circuit-breaker evaluation would
    // shrink the count to <= max_delete_count and bypass the breaker.
    task.max_delete_count = expected_count - 1;

    let planned = coord
        .plan_task_local_changes_snapshot(
            &task,
            &drive,
            &changes,
            &IncrementalApplySnapshot::default(),
            "ManualIncremental",
            false,
        )
        .await
        .unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&locked_dir, std::fs::Permissions::from_mode(0o755));
        let _ = std::fs::set_permissions(&locked_strm, std::fs::Permissions::from_mode(0o644));
    }

    assert!(
        planned.stats.circuit_breaker_triggered,
        "PermissionDenied and unprobeable paths must still count toward delete circuit breaker"
    );
    assert!(
        planned.stats.errors.is_empty(),
        "probe_pending_file_deletes must not run or pollute stats.errors when circuit breaker triggers: {:?}",
        planned.stats.errors
    );
    let batch = planned
        .deferred_pending_approval
        .expect("circuit breaker must produce a PendingApprovalBatch");
    assert_eq!(batch.delete_strm_paths.len(), expected_count);
    assert!(batch
        .delete_strm_paths
        .contains(&normal_strm.to_string_lossy().to_string()));
    assert!(batch
        .delete_strm_paths
        .contains(&dir_obstruction_strm.to_string_lossy().to_string()));
    #[cfg(unix)]
    assert!(batch
        .delete_strm_paths
        .contains(&locked_strm.to_string_lossy().to_string()));

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_deferred_skip_local_deletes_cleans_up_staged_meta_downloads() {
    let tmp = TempDir::new().unwrap();
    let (db, coord) = make_test_coord(&tmp.path().join("defer_stage_cleanup.db"));
    let cfg = db.load_config().unwrap();

    let strm_root = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_root).unwrap();
    let old_strm = strm_root.join("Old.strm");
    std::fs::write(&old_strm, "old").unwrap();

    let stage_dir = strm_root.join(".stage_test_cleanup");
    std::fs::create_dir_all(&stage_dir).unwrap();
    let staged_file = stage_dir.join("0.tmp");
    std::fs::write(&staged_file, "<movie/>").unwrap();
    let target_meta = strm_root.join("New.nfo");

    let drive = make_test_drive("drv_stage", "acc_stage", "Movies");
    let mut task = make_test_task("task_stage", "StageCleanup", &drive.drive_id, &strm_root);
    task.download_missing_meta = true;

    let changes = vec![make_removed_change(
        "f_old",
        &drive.drive_id,
        false,
        "Old.mkv",
        "Old.mkv",
    )];
    let mut planned = coord
        .plan_task_local_changes_snapshot(
            &task,
            &drive,
            &changes,
            &IncrementalApplySnapshot::default(),
            "ManualIncremental",
            false,
        )
        .await
        .unwrap();
    assert!(
        !planned.strms_applied_pre_commit,
        "pending delete must defer STRM creates"
    );
    planned.staged_meta_downloads = Some(StagedMetaDownloadBatch::new_for_test(
        stage_dir.clone(),
        vec![(
            0,
            staged_file,
            target_meta.clone(),
            "New.nfo".into(),
            DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "metadata".into(),
                is_dir: false,
                cloud_rel_path: "/Movies/New.nfo".into(),
                local_path: target_meta.to_string_lossy().to_string(),
                file_size: 8,
            },
        )],
    ));

    let (stats, _pd, actual_net_deletes, _telemetry) = coord
        .apply_committed_task_local_changes(&task, &drive, &cfg, false, true, planned)
        .await
        .unwrap();

    assert_eq!(actual_net_deletes, 0);
    assert_eq!(stats.meta_downloaded, 0);
    assert!(old_strm.exists(), "deferred skip must keep old STRM");
    assert!(
        !target_meta.exists(),
        "deferred skip with pending deletes must not move staged metadata into place"
    );
    assert!(
        !stage_dir.exists(),
        "deferred skip must clean up temp staging directory"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_execute_local_deletes_and_strm_update_enforce_max_sample_actions() {
    let tmp = TempDir::new().unwrap();
    let strm_root = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_root).unwrap();

    let total = crate::engine::MAX_SAMPLE_ACTIONS + 25;
    let mut pending_strm_deletes = Vec::with_capacity(total);
    for idx in 0..total {
        let p = strm_root.join(format!("ep_{idx:03}.strm"));
        std::fs::write(&p, "http://example/video.mkv").unwrap();
        pending_strm_deletes.push(PendingStrmDelete {
            local_path: p,
            rel_label: format!("Show/ep_{idx:03}.strm"),
            mapping_strm_root: strm_root.clone(),
            cloud_full_path: format!("/Shows/Show/ep_{idx:03}.mkv"),
        });
    }

    let outcome = run_blocking_local_deletes(
        Vec::new(),
        pending_strm_deletes,
        Vec::new(),
        LocalDeleteConfig {
            meta_exts: HashSet::new(),
            protect_subs: false,
            direct_fastpath: false,
            enable_gc: false,
            clean_empty: false,
            dry_run: false,
        },
    )
    .await
    .unwrap();

    assert_eq!(outcome.strm_deleted, total);
    assert_eq!(
        outcome.sample_actions.len(),
        crate::engine::MAX_SAMPLE_ACTIONS
    );
    assert!(outcome
        .sample_actions
        .iter()
        .all(|line| line.starts_with("[-STRM] ")));

    let mut stats = SyncExecutionStats::default();
    let mut candidate_events = Vec::new();
    for idx in 0..total {
        record_strm_write_outcome(
            StrmWriteOutcome::Updated,
            format!("/Movies/Movie_{idx:03}.mkv"),
            format!("Movies/Movie_{idx:03}.strm"),
            strm_root.join(format!("Movie_{idx:03}.strm")),
            1024,
            &mut stats,
            &mut candidate_events,
        );
    }
    assert_eq!(stats.strm_updated, total);
    assert_eq!(
        stats.sample_actions.len(),
        crate::engine::MAX_SAMPLE_ACTIONS
    );
    assert_eq!(stats.sample_actions[0], "[~STRM] Movies/Movie_000.strm");
}

#[tokio::test]
async fn test_classify_modified_wash_upgrade_and_metadata_fast_skip() {
    let tmp = TempDir::new().unwrap();
    let (_db, coord) = make_test_coord(&tmp.path().join("classify_mod.db"));
    let strm_root = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_root).unwrap();

    std::fs::write(strm_root.join("Wash.strm"), "https://example.com/Wash.mkv").unwrap();
    std::fs::write(strm_root.join("Wash.bif"), "cache").unwrap();
    std::fs::write(strm_root.join("SameMeta.nfo"), "<nfo/>").unwrap();

    let drive = make_test_drive("drv_mod", "acc_mod", "Movies");
    let mut task = make_test_task("t_mod", "ModTask", &drive.drive_id, &strm_root);
    task.download_missing_meta = true;
    task.conflict_policy = MetaConflictPolicy::CloudOverwrite;

    let changes = vec![
        // In-place directory modification is a no-op.
        ResolvedCloudChange {
            file_id: "d_noop".into(),
            is_dir: true,
            old_path: Some("/Movies/Dir".into()),
            new_path: Some("/Movies/Dir".into()),
            old_parent_id: drive.drive_id.clone(),
            old_name: "Dir".into(),
            old_md5: String::new(),
            old_size: 0,
            new_node: None,
            deleted_subtree_files: 0,
        },
        // In-place STRM wash upgrade (size changed).
        ResolvedCloudChange {
            file_id: "f_wash".into(),
            is_dir: false,
            old_path: Some("/Movies/Wash.mkv".into()),
            new_path: Some("/Movies/Wash.mkv".into()),
            old_parent_id: drive.drive_id.clone(),
            old_name: "Wash.mkv".into(),
            old_md5: "md5_a".into(),
            old_size: 1000,
            new_node: Some(make_test_node(
                "f_wash",
                &drive.drive_id,
                &drive.drive_id,
                "Wash.mkv",
                false,
                2000,
                "md5_b",
            )),
            deleted_subtree_files: 0,
        },
        // In-place metadata unchanged + local exists -> fast-skipped (not queued for download).
        ResolvedCloudChange {
            file_id: "f_same_nfo".into(),
            is_dir: false,
            old_path: Some("/Movies/SameMeta.nfo".into()),
            new_path: Some("/Movies/SameMeta.nfo".into()),
            old_parent_id: drive.drive_id.clone(),
            old_name: "SameMeta.nfo".into(),
            old_md5: "same_md5".into(),
            old_size: 10,
            new_node: Some(make_test_node(
                "f_same_nfo",
                &drive.drive_id,
                &drive.drive_id,
                "SameMeta.nfo",
                false,
                10,
                "same_md5",
            )),
            deleted_subtree_files: 0,
        },
        // In-place metadata unchanged on cloud but missing locally -> queued for download.
        ResolvedCloudChange {
            file_id: "f_miss_nfo".into(),
            is_dir: false,
            old_path: Some("/Movies/MissingMeta.nfo".into()),
            new_path: Some("/Movies/MissingMeta.nfo".into()),
            old_parent_id: drive.drive_id.clone(),
            old_name: "MissingMeta.nfo".into(),
            old_md5: "same_md5".into(),
            old_size: 10,
            new_node: Some(make_test_node(
                "f_miss_nfo",
                &drive.drive_id,
                &drive.drive_id,
                "MissingMeta.nfo",
                false,
                10,
                "same_md5",
            )),
            deleted_subtree_files: 0,
        },
    ];

    let planned = coord
        .plan_task_local_changes_snapshot(
            &task,
            &drive,
            &changes,
            &IncrementalApplySnapshot::default(),
            "ManualIncremental",
            false,
        )
        .await
        .unwrap();

    assert_eq!(planned.stats.wash_upgrades_refreshed, 1);
    assert!(!strm_root.join("Wash.bif").exists());
    assert_eq!(planned.pending_meta_dls.len(), 1);
    assert_eq!(planned.pending_meta_dls[0].rel_path, "MissingMeta.nfo");

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_classify_surviving_sibling_and_removed_meta_policies() {
    let tmp = TempDir::new().unwrap();
    let (_db, coord) = make_test_coord(&tmp.path().join("classify_sibling.db"));
    let strm_root = tmp.path().join("strm");
    std::fs::create_dir_all(strm_root.join("DupDir")).unwrap();
    std::fs::write(strm_root.join("DupFile.strm"), "x").unwrap();
    std::fs::write(strm_root.join("MovedDup.strm"), "x").unwrap();
    std::fs::write(strm_root.join("DeleteMe.nfo"), "<nfo/>").unwrap();

    let drive = make_test_drive("drv_sib", "acc_sib", "Movies");
    let mut task = make_test_task("t_sib", "SibTask", &drive.drive_id, &strm_root);
    task.local_only_policy = MetaLocalOnlyPolicy::DeleteLocal;

    let mut snap = IncrementalApplySnapshot::default();
    snap.surviving_siblings.insert(
        (drive.drive_id.clone(), "DupFile.mkv".into(), "f_dup".into()),
        true,
    );
    snap.surviving_siblings.insert(
        (
            drive.drive_id.clone(),
            "MovedDup.mkv".into(),
            "f_mdup".into(),
        ),
        true,
    );
    snap.surviving_siblings.insert(
        (drive.drive_id.clone(), "DupDir".into(), "d_dup".into()),
        true,
    );

    let changes = vec![
        make_removed_change(
            "f_dup",
            &drive.drive_id,
            false,
            "DupFile.mkv",
            "DupFile.mkv",
        ),
        ResolvedCloudChange {
            file_id: "f_mdup".into(),
            is_dir: false,
            old_path: Some("/Movies/MovedDup.mkv".into()),
            new_path: Some("/Movies/MovedDupNew.mkv".into()),
            old_parent_id: drive.drive_id.clone(),
            old_name: "MovedDup.mkv".into(),
            old_md5: String::new(),
            old_size: 100,
            new_node: Some(make_test_node(
                "f_mdup",
                &drive.drive_id,
                &drive.drive_id,
                "MovedDupNew.mkv",
                false,
                100,
                "",
            )),
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "d_dup".into(),
            is_dir: true,
            old_path: Some("/Movies/DupDir".into()),
            new_path: Some("/Movies/DupDirNew".into()),
            old_parent_id: drive.drive_id.clone(),
            old_name: "DupDir".into(),
            old_md5: String::new(),
            old_size: 0,
            new_node: None,
            deleted_subtree_files: 0,
        },
        make_removed_change(
            "f_nfo",
            &drive.drive_id,
            false,
            "DeleteMe.nfo",
            "DeleteMe.nfo",
        ),
    ];

    let planned = coord
        .plan_task_local_changes_snapshot(
            &task,
            &drive,
            &changes,
            &snap,
            "ManualIncremental",
            false,
        )
        .await
        .unwrap();

    assert_eq!(planned.stats.duplicate_siblings_spared, 3);
    assert!(planned.plan.pending_strm_deletes.is_empty());
    assert!(planned.plan.pending_folder_deletes.is_empty());
    assert_eq!(planned.plan.pending_meta_deletes.len(), 1);
    assert_eq!(
        planned.plan.pending_meta_deletes[0].rel_label,
        "DeleteMe.nfo"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_pre_commit_strm_fastpath_and_deferred_net_delete_accounting() {
    let tmp = TempDir::new().unwrap();
    let (db, coord) = make_test_coord(&tmp.path().join("commit_flow.db"));
    let cfg = db.load_config().unwrap();
    let strm_root = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_root).unwrap();

    let drive = make_test_drive("drv_cf", "acc_cf", "Movies");
    let task = make_test_task("t_cf", "CommitFlow", &drive.drive_id, &strm_root);

    // Add-only batch runs STRM creation pre-commit and commits staged metadata even if skip_local_deletes is true.
    let stage_dir = strm_root.join(".stage_precommit");
    std::fs::create_dir_all(&stage_dir).unwrap();
    let staged_file = stage_dir.join("0.tmp");
    std::fs::write(&staged_file, "<movie/>").unwrap();
    let target_meta = strm_root.join("Added.nfo");

    let add_changes = vec![ResolvedCloudChange {
        file_id: "f_add".into(),
        is_dir: false,
        old_path: None,
        new_path: Some("/Movies/Added.mkv".into()),
        old_parent_id: String::new(),
        old_name: String::new(),
        old_md5: String::new(),
        old_size: 0,
        new_node: Some(make_test_node(
            "f_add",
            &drive.drive_id,
            &drive.drive_id,
            "Added.mkv",
            false,
            1024,
            "",
        )),
        deleted_subtree_files: 0,
    }];
    let mut planned = coord
        .plan_task_local_changes_snapshot(
            &task,
            &drive,
            &add_changes,
            &IncrementalApplySnapshot::default(),
            "ManualIncremental",
            false,
        )
        .await
        .unwrap();
    assert!(planned.strms_applied_pre_commit);
    assert!(strm_root.join("Added.strm").exists());
    planned.staged_meta_downloads = Some(StagedMetaDownloadBatch::new_for_test(
        stage_dir,
        vec![(
            0,
            staged_file,
            target_meta.clone(),
            "Added.nfo".into(),
            DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "metadata".into(),
                is_dir: false,
                cloud_rel_path: "/Movies/Added.nfo".into(),
                local_path: target_meta.to_string_lossy().to_string(),
                file_size: 8,
            },
        )],
    ));

    let (stats, pd, net_del, telemetry) = coord
        .apply_committed_task_local_changes(&task, &drive, &cfg, false, true, planned)
        .await
        .unwrap();
    assert_eq!(stats.strm_created, 1);
    assert_eq!(stats.meta_downloaded, 1);
    assert_eq!(net_del, 0);
    assert!(telemetry.is_none());
    assert!(pd.is_some());
    assert!(target_meta.exists());

    // Delete 2 + create 1 -> deferred apply yields actual_net_deletes == 1.
    std::fs::write(strm_root.join("Del1.strm"), "x").unwrap();
    std::fs::write(strm_root.join("Del2.strm"), "x").unwrap();
    let mix_changes = vec![
        make_removed_change("d1", &drive.drive_id, false, "Del1.mkv", "Del1.mkv"),
        make_removed_change("d2", &drive.drive_id, false, "Del2.mkv", "Del2.mkv"),
        ResolvedCloudChange {
            file_id: "c1".into(),
            is_dir: false,
            old_path: None,
            new_path: Some("/Movies/NewOne.mkv".into()),
            old_parent_id: String::new(),
            old_name: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(make_test_node(
                "c1",
                &drive.drive_id,
                &drive.drive_id,
                "NewOne.mkv",
                false,
                1024,
                "",
            )),
            deleted_subtree_files: 0,
        },
    ];
    let planned_mix = coord
        .plan_task_local_changes_snapshot(
            &task,
            &drive,
            &mix_changes,
            &IncrementalApplySnapshot::default(),
            "ManualIncremental",
            false,
        )
        .await
        .unwrap();
    assert!(!planned_mix.strms_applied_pre_commit);

    let (mix_stats, mix_pd, mix_net_del, _) = coord
        .apply_committed_task_local_changes(&task, &drive, &cfg, false, false, planned_mix)
        .await
        .unwrap();
    assert_eq!(mix_stats.strm_deleted, 2);
    assert_eq!(mix_stats.strm_created, 1);
    assert_eq!(mix_net_del, 1);
    assert!(mix_pd.is_some());
    assert!(!strm_root.join("Del1.strm").exists());
    assert!(!strm_root.join("Del2.strm").exists());
    assert!(strm_root.join("NewOne.strm").exists());

    coord.shutdown_log_writer().await;
}
