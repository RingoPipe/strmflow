use super::super::state::{FullSyncRules, FullSyncRunState, LocalOnlyMetaItem};
use super::classify::classify_local_only_metadata;
use super::delete::delete_or_defer_local_only_metas;
use super::upload::preload_local_upload_bytes;
use crate::engine::CircuitBreakerReason;
use crate::job_control::JobControl;
use crate::metadata_transfer::MetaUploadItem;
use crate::models::{MetaLocalOnlyPolicy, PendingApprovalBatch, SyncTask};
use std::sync::Arc;

#[tokio::test]
async fn classify_local_only_metadata_filters_missing_and_builds_parent_paths() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root_nfo = dir.path().join("root.nfo");
    let nested_nfo = dir.path().join("season/ep1.nfo");
    let missing_nfo = dir.path().join("missing.nfo");
    std::fs::create_dir_all(nested_nfo.parent().expect("parent")).expect("mkdir");
    std::fs::write(&root_nfo, b"<movie/>").expect("write root");
    std::fs::write(&nested_nfo, b"<episode/>").expect("write nested");

    let task = SyncTask {
        id: "t1".into(),
        name: "task".into(),
        local_only_policy: MetaLocalOnlyPolicy::UploadToCloud,
        upload_meta_whitelist: ".nfo".into(),
        ..Default::default()
    };
    let rules = FullSyncRules::from_task(&task);
    let make_items = || {
        vec![
            LocalOnlyMetaItem {
                local_path: root_nfo.clone(),
                rel_path: "root.nfo".into(),
                ext: ".nfo".into(),
                cloud_path: "/media/".into(),
            },
            LocalOnlyMetaItem {
                local_path: nested_nfo.clone(),
                rel_path: "season/ep1.nfo".into(),
                ext: ".nfo".into(),
                cloud_path: "/media/".into(),
            },
            LocalOnlyMetaItem {
                local_path: missing_nfo.clone(),
                rel_path: "missing.nfo".into(),
                ext: ".nfo".into(),
                cloud_path: "/media/".into(),
            },
        ]
    };

    let ctrl = Arc::new(JobControl::new());
    let classified = classify_local_only_metadata(&task, &rules, true, &ctrl, make_items())
        .await
        .expect("classify with drive");
    assert!(!classified.cancelled);
    assert!(classified.local_metas_to_delete.is_empty());
    assert_eq!(classified.upload_candidates.len(), 2);
    assert_eq!(classified.upload_candidates[0].1, "/media/");
    assert_eq!(classified.upload_candidates[1].1, "/media/season");

    let without_drive = classify_local_only_metadata(&task, &rules, false, &ctrl, make_items())
        .await
        .expect("classify without drive");
    assert!(!without_drive.cancelled);
    assert!(without_drive.upload_candidates.is_empty());
    assert!(without_drive.local_metas_to_delete.is_empty());

    let cancelled_ctrl = Arc::new(JobControl::new());
    cancelled_ctrl.cancel();
    let cancelled =
        classify_local_only_metadata(&task, &rules, true, &cancelled_ctrl, make_items())
            .await
            .expect("classify cancelled");
    assert!(cancelled.cancelled);
    assert!(cancelled.upload_candidates.is_empty());
    assert!(cancelled.local_metas_to_delete.is_empty());
}

#[tokio::test]
async fn delete_or_defer_respects_dry_run_and_circuit_breaker() {
    let dir = tempfile::tempdir().expect("tempdir");
    let keep_file = dir.path().join("dry.nfo");
    let remove_file = dir.path().join("real.nfo");
    std::fs::write(&keep_file, b"a").expect("write keep");
    std::fs::write(&remove_file, b"b").expect("write remove");

    let task = SyncTask::default();
    let ctrl = Arc::new(JobControl::new());
    let mut state = FullSyncRunState::new(&task, "full", true, None);
    let mut pending = None;

    delete_or_defer_local_only_metas(
        true,
        &ctrl,
        vec![(keep_file.clone(), "dry.nfo".into())],
        &mut pending,
        &mut state,
    )
    .await
    .expect("dry run delete");
    assert!(keep_file.exists());
    assert_eq!(state.stats.meta_deleted_or_gc, 1);

    let mut cb_state = FullSyncRunState::new(&task, "full", false, None);
    cb_state.stats.circuit_breaker_triggered = true;
    let mut cb_pending = Some((PendingApprovalBatch::default(), CircuitBreakerReason::Ratio));
    delete_or_defer_local_only_metas(
        false,
        &ctrl,
        vec![(keep_file.clone(), "dry.nfo".into())],
        &mut cb_pending,
        &mut cb_state,
    )
    .await
    .expect("deferred delete");
    assert!(keep_file.exists());
    assert_eq!(
        cb_pending
            .as_ref()
            .expect("pending")
            .0
            .delete_meta_paths
            .len(),
        1
    );

    let cancelled_ctrl = Arc::new(JobControl::new());
    cancelled_ctrl.cancel();
    let mut cancelled_state = FullSyncRunState::new(&task, "full", false, None);
    delete_or_defer_local_only_metas(
        false,
        &cancelled_ctrl,
        vec![(remove_file.clone(), "real.nfo".into())],
        &mut pending,
        &mut cancelled_state,
    )
    .await
    .expect("cancelled delete");
    assert!(cancelled_state.was_cancelled);
    assert!(remove_file.exists());
    assert_eq!(cancelled_state.stats.meta_deleted_or_gc, 0);

    let mut real_state = FullSyncRunState::new(&task, "full", false, None);
    delete_or_defer_local_only_metas(
        false,
        &ctrl,
        vec![(remove_file.clone(), "real.nfo".into())],
        &mut pending,
        &mut real_state,
    )
    .await
    .expect("real delete");
    assert!(!remove_file.exists());
    assert_eq!(real_state.stats.meta_deleted_or_gc, 1);
}

#[tokio::test]
async fn preload_local_upload_bytes_populates_or_marks_cancelled() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("movie.nfo");
    std::fs::write(&src, b"<movie>ok</movie>").expect("write nfo");

    let make_item = || MetaUploadItem {
        drive_id: "d1".into(),
        parent_id: "p1".into(),
        existing_file_id: None,
        file_name: "movie.nfo".into(),
        rel_path: "movie.nfo".into(),
        src: src.clone(),
        preloaded_bytes: None,
    };

    let task = SyncTask::default();
    let ctrl = Arc::new(JobControl::new());
    let mut state = FullSyncRunState::new(&task, "full", false, None);
    preload_local_upload_bytes(&ctrl, vec![make_item()], &mut state)
        .await
        .expect("preload");
    assert!(!state.was_cancelled);
    assert_eq!(state.pending_local_meta_ups.len(), 1);
    assert_eq!(
        state.pending_local_meta_ups[0].preloaded_bytes.as_deref(),
        Some(b"<movie>ok</movie>".as_slice())
    );

    ctrl.cancel();
    let mut cancelled_state = FullSyncRunState::new(&task, "full", false, None);
    preload_local_upload_bytes(&ctrl, vec![make_item()], &mut cancelled_state)
        .await
        .expect("preload cancelled");
    assert!(cancelled_state.was_cancelled);
    assert!(cancelled_state.pending_local_meta_ups.is_empty());
}
