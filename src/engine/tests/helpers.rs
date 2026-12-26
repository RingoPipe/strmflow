use super::*;
use crate::db::Database;
use crate::gdrive::DriveChangeEntry;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[test]
fn test_four_quadrant_monitor_scope_stripping() {
    let prefix = SyncCoordinator::normalize_monitor_prefix("pilipili", "/pilipili/连载动漫");
    assert_eq!(prefix, "/pilipili/连载动漫");
    assert_eq!(
        SyncCoordinator::strip_monitor_scope("/pilipili/连载动漫/凡人/S01E01.mkv", &prefix),
        Some("凡人/S01E01.mkv".to_string())
    );
    assert_eq!(
        SyncCoordinator::strip_monitor_scope("/pilipili/连载动漫2/S01E01.mkv", &prefix),
        None
    );
    assert_eq!(
        SyncCoordinator::strip_monitor_scope("/pilipili/剧场版/铃芽之旅.mkv", &prefix),
        None
    );
}

#[test]
fn test_multi_folder_mapping_roots_and_mount_derivation() {
    let base = Path::new("/Media/strm/Anime");
    assert_eq!(
        SyncCoordinator::resolve_mapping_strm_root(base, "2026新番"),
        PathBuf::from("/Media/strm/Anime").join("2026新番")
    );
    assert_eq!(
        SyncCoordinator::resolve_mapping_strm_root(base, ""),
        PathBuf::from("/Media/strm/Anime")
    );
    assert_eq!(
        SyncCoordinator::resolve_mapping_strm_root(base, "Re:Zero"),
        PathBuf::from("/Media/strm/Anime")
            .join(crate::path_utils::sanitize_local_segment("Re:Zero").as_ref())
    );
    assert_eq!(
        SyncCoordinator::resolve_mapping_strm_root(base, "C:/strm"),
        PathBuf::from("C:/strm")
    );
    assert_eq!(
        SyncCoordinator::resolve_mapping_strm_root(base, r"C:\strm"),
        PathBuf::from(r"C:\strm")
    );
    assert_eq!(
        SyncCoordinator::resolve_mapping_strm_root(base, "/strm"),
        PathBuf::from("/strm")
    );
    assert_eq!(
        SyncCoordinator::resolve_mapping_strm_root(base, r"\\server\share\strm"),
        PathBuf::from(r"\\server\share\strm")
    );

    let m = TaskFolderMapping {
        cloud_path: "/pilipili2/2026新番".into(),
        cloud_folder_id: "f1".into(),
        strm_sub_dir: "2026新番".into(),
        local_mount_path: String::new(),
    };
    let task = SyncTask {
        id: "t1".into(),
        name: "Anime".into(),
        enabled: true,
        drive_id: "d1".into(),
        cloud_monitor_path: "/".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: "/mnt/rclone/pilipili2".into(),
        strm_output_dir: "/Media/strm/Anime".into(),
        folder_mappings: vec![m.clone()],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: true,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 0,
        num_threads: 4,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Local,
        cloud_link_type: CloudLinkType::Cd2,
        cloud_base_url: String::new(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 10,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: ".nfo".into(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: false,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 200,
        max_delete_ratio: 0.15,
        last_run_at: None,
        last_status: String::new(),
    };
    assert_eq!(
        SyncCoordinator::resolve_mapping_mount_root(&task, "pilipili2", &m),
        "/mnt/rclone/pilipili2/2026新番"
    );

    // Whitespace-only local_mount_path falls back to task.local_mount_root on Unix and Windows
    let whitespace_override = TaskFolderMapping {
        local_mount_path: "   ".into(),
        ..m.clone()
    };
    assert_eq!(
        SyncCoordinator::resolve_mapping_mount_root(&task, "pilipili2", &whitespace_override),
        "/mnt/rclone/pilipili2/2026新番"
    );

    let mut win_task = task.clone();
    win_task.local_mount_root = r"D:\Rclone\pilipili2\".into();
    assert_eq!(
        SyncCoordinator::resolve_mapping_mount_root(&win_task, "pilipili2", &whitespace_override),
        r"D:\Rclone\pilipili2\2026新番"
    );

    // Explicit per-mapping local_mount_path overrides task.local_mount_root
    let explicit_unix = TaskFolderMapping {
        local_mount_path: " /mnt/custom/anime ".into(),
        ..m.clone()
    };
    assert_eq!(
        SyncCoordinator::resolve_mapping_mount_root(&task, "pilipili2", &explicit_unix),
        "/mnt/custom/anime"
    );

    let explicit_win = TaskFolderMapping {
        local_mount_path: r"E:\Mounts\Anime".into(),
        ..m
    };
    assert_eq!(
        SyncCoordinator::resolve_mapping_mount_root(&win_task, "pilipili2", &explicit_win),
        r"E:\Mounts\Anime"
    );
}

#[test]
fn test_parse_media_title_and_episode() {
    let (title, ep, fname) = parse_media_title_and_episode(
        "BanG.Dream!.YUME∞MITA (2026)/Season 1/BanG.Dream!.YUME∞MITA S01E13 1080p.WEB-DL.mkv",
    );
    assert_eq!(title, "BanG.Dream!.YUME∞MITA");
    assert_eq!(ep, "S01E13 · 1080p");
    assert_eq!(fname, "BanG.Dream!.YUME∞MITA S01E13 1080p.WEB-DL.mkv");

    let (t2, ep2, _) =
        parse_media_title_and_episode("测试番剧 (2026)/Season 1/TestAnime S01E01 2160p.BDRip.mkv");
    assert_eq!(t2, "测试番剧");
    assert_eq!(ep2, "S01E01 · 2160p");
}

#[test]
fn test_coalesce_raw_changes_keeps_latest_state() {
    let mk_node = |id: &str, name: &str| CloudNode {
        id: id.into(),
        drive_id: "d1".into(),
        parent_id: "p1".into(),
        name: name.into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 100,
        md5_checksum: "abc".into(),
        modified_time: 1,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let raw = vec![
        // Uploaded then renamed -> keep renamed only
        DriveChangeEntry {
            file_id: "f1".into(),
            removed_or_trashed: false,
            node: Some(mk_node("f1", "ep1_tmp.mkv")),
        },
        // Uploaded then trashed -> keep removed_or_trashed=true only
        DriveChangeEntry {
            file_id: "f2".into(),
            removed_or_trashed: false,
            node: Some(mk_node("f2", "ep2_tmp.mkv")),
        },
        DriveChangeEntry {
            file_id: "f1".into(),
            removed_or_trashed: false,
            node: Some(mk_node("f1", "ep1_final.mkv")),
        },
        DriveChangeEntry {
            file_id: "f2".into(),
            removed_or_trashed: true,
            node: None,
        },
    ];
    let out = SyncCoordinator::coalesce_raw_changes(raw);
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].file_id, "f1");
    assert!(!out[0].removed_or_trashed);
    assert_eq!(out[0].node.as_ref().unwrap().name, "ep1_final.mkv");
    assert_eq!(out[1].file_id, "f2");
    assert!(out[1].removed_or_trashed);
}

#[test]
fn test_circuit_breaker_daily_deletes_vs_real_wipeout() {
    // 1. Deleting 9 or 12 episodes in a 40-file sandbox must NOT trigger
    assert!(SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 9, 0, 40).is_none());
    assert!(SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 12, 0, 40).is_none());

    // 2. Deleting a 24-episode anime in a 150-file library must NOT trigger (< 50 ratio floor)
    assert!(SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 24, 0, 150).is_none());

    // 3. Moving/renaming a 300-episode show (+300 / -300, net=0) must NOT trigger
    assert!(
        SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 300, 300, 500).is_none()
    );

    // 4. Genuine large wipeout: net 80 / 300 = 26.7% (> 15% and >= 50 floor and >= 100 base) MUST trigger
    let ratio_trigger =
        SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 80, 0, 300)
            .expect("ratio guard must trigger");
    assert_eq!(ratio_trigger.reason.as_str(), "ratio");

    // 5. Exceeding absolute max_delete_count (201 > 200) MUST trigger
    let count_trigger =
        SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 201, 0, 5000)
            .expect("count guard must trigger");
    assert_eq!(count_trigger.reason.as_str(), "count");

    // 6. 100% library wipeout on a 40-file library (40/40) MUST trigger
    let wipeout_trigger =
        SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 40, 0, 40)
            .expect("wipeout guard must trigger");
    assert_eq!(wipeout_trigger.reason.as_str(), "wipeout");

    // 7. Disabled circuit breaker never triggers
    assert!(
        SyncCoordinator::should_trigger_circuit_breaker(false, 200, 0.15, 500, 0, 500).is_none()
    );

    // Sliding-window trigger distinguishes current vs recent deletes in structured meta and reason
    let win_trigger =
        SyncCoordinator::evaluate_circuit_breaker_with_window(true, 200, 0.15, 1, 200, 15, 5000)
            .expect("sliding window count guard must trigger");
    assert_eq!(win_trigger.reason.as_str(), "count");
    assert_eq!(win_trigger.meta.rule, "count");
    assert_eq!(win_trigger.meta.source, None);
    assert_eq!(win_trigger.meta.current_net_deletes, 1);
    assert_eq!(win_trigger.meta.recent_net_deletes, 200);
    assert_eq!(win_trigger.meta.window_minutes, 15);
    assert_eq!(win_trigger.meta.threshold_count, 200);
    assert!(win_trigger.message.contains("15m 累计净删 201/200"));
    assert!(win_trigger.message.contains("本次 1 / 前序 200"));
}

#[test]
fn test_evaluate_circuit_breaker_with_window_ratio_wipeout_and_sanitized_thresholds() {
    let ratio_win =
        SyncCoordinator::evaluate_circuit_breaker_with_window(true, 200, 0.15, 10, 50, 15, 300)
            .expect("sliding window ratio guard must trigger");
    assert_eq!(ratio_win.reason.as_str(), "ratio");
    assert_eq!(ratio_win.meta.rule, "ratio");
    assert_eq!(ratio_win.meta.source, None);
    assert_eq!(ratio_win.meta.current_net_deletes, 10);
    assert_eq!(ratio_win.meta.recent_net_deletes, 50);
    assert_eq!(ratio_win.meta.window_minutes, 15);
    assert_eq!(ratio_win.meta.total_existing_strms, 300);
    assert!((ratio_win.meta.threshold_ratio - 0.15).abs() < f64::EPSILON);
    assert!(ratio_win.message.contains("20.0% > 15%"));

    let wipeout_win =
        SyncCoordinator::evaluate_circuit_breaker_with_window(true, 200, 0.15, 5, 20, 15, 25)
            .expect("sliding window wipeout guard must trigger");
    assert_eq!(wipeout_win.reason.as_str(), "wipeout");
    assert_eq!(wipeout_win.meta.rule, "wipeout");
    assert_eq!(wipeout_win.meta.window_minutes, 15);
    assert_eq!(wipeout_win.meta.total_existing_strms, 25);
    assert!(wipeout_win.message.contains("15m 累计净删 25/25"));

    for bad_ratio in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(
            SyncCoordinator::evaluate_circuit_breaker_with_window(
                true, 200, bad_ratio, 60, 0, 0, 300
            )
            .is_none(),
            "non-finite max_delete_ratio ({bad_ratio}) must not trigger ratio guard"
        );
        let count_hit = SyncCoordinator::evaluate_circuit_breaker_with_window(
            true, 50, bad_ratio, 51, 0, 0, 300,
        )
        .expect("count guard must still trigger when ratio is non-finite");
        assert_eq!(count_hit.meta.threshold_ratio, 0.0);
        assert!(!count_hit.message.contains("inf"));
        assert!(!count_hit.message.contains("NaN"));
    }

    let neg_ratio =
        SyncCoordinator::evaluate_circuit_breaker_with_window(true, 200, -0.2, 60, 0, 0, 300)
            .expect("negative max_delete_ratio clamped to 0.0 must trigger ratio guard");
    assert_eq!(neg_ratio.reason.as_str(), "ratio");
    assert_eq!(neg_ratio.meta.threshold_ratio, 0.0);
    assert!(neg_ratio.message.contains("20.0% > 0%"));
    assert!(!neg_ratio.message.contains("-20%"));
}

#[test]
fn test_circuit_breaker_meta_partial_json_deserialization_and_source_roundtrip() {
    let partial_json = serde_json::json!({
        "id": "batch-partial",
        "task_id": "t1",
        "task_name": "Partial Task",
        "created_at": "2026-12-20T00:00:00Z",
        "reason": "legacy fallback",
        "breaker_meta": {
            "current_net_deletes": 12
        }
    });
    let parsed: crate::models::PendingApprovalBatch =
        serde_json::from_value(partial_json).expect("partial breaker_meta must deserialize");
    let meta = parsed.breaker_meta.expect("breaker_meta must be present");
    assert_eq!(meta.rule, "");
    assert_eq!(meta.source, None);
    assert_eq!(meta.current_net_deletes, 12);

    let serialized = serde_json::to_value(&meta).unwrap();
    assert!(
        serialized.get("source").is_none(),
        "None source must be omitted from JSON"
    );

    let emby_meta = crate::models::CircuitBreakerMeta {
        rule: "ratio".to_string(),
        source: Some("emby_webhook".to_string()),
        current_net_deletes: 10,
        recent_net_deletes: 50,
        window_minutes: 15,
        threshold_count: 200,
        threshold_ratio: 0.15,
        total_existing_strms: 300,
    };
    let roundtrip: crate::models::CircuitBreakerMeta =
        serde_json::from_str(&serde_json::to_string(&emby_meta).unwrap()).unwrap();
    assert_eq!(roundtrip.source.as_deref(), Some("emby_webhook"));
}

#[test]
fn test_circuit_breaker_scan_requirement_bounds_and_edge_cases() {
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(false, 200, 0.15, 500, 0),
        CircuitBreakerScanRequirement::NotNeeded
    );
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 200, 0.15, 0, 0),
        CircuitBreakerScanRequirement::NotNeeded
    );
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 200, 0.15, 30, 30),
        CircuitBreakerScanRequirement::NotNeeded
    );
    // Default limits with 1..19 net deletes can never trigger wipeout, count, or ratio guards.
    for net in 1..20 {
        assert_eq!(
            SyncCoordinator::circuit_breaker_scan_requirement(true, 200, 0.15, net, 0),
            CircuitBreakerScanRequirement::NotNeeded
        );
    }
    // Below wipeout floor (20) but above max_delete_count: count limit trips without scanning.
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 5, 0.15, 10, 0),
        CircuitBreakerScanRequirement::NotNeeded
    );
    // At or above wipeout floor (20) and above max_delete_count: need net + 1 to preserve wipeout reason.
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 10, 0.15, 25, 0),
        CircuitBreakerScanRequirement::Bounded(26)
    );
    // 20..49 deletes under default limits only need the wipeout bound (net + 1).
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 200, 0.15, 20, 0),
        CircuitBreakerScanRequirement::Bounded(21)
    );
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 200, 0.15, 49, 0),
        CircuitBreakerScanRequirement::Bounded(50)
    );
    // 50 deletes under 0.15 ratio needs at most 334 existing strms (50 / 334 <= 0.15 < 50 / 333).
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 200, 0.15, 50, 0),
        CircuitBreakerScanRequirement::Bounded(334)
    );
    // NaN ratio makes the ratio branch unreachable, leaving only wipeout bound when net >= 20.
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 200, f64::NAN, 50, 0),
        CircuitBreakerScanRequirement::Bounded(51)
    );
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 10, f64::NAN, 10, 0),
        CircuitBreakerScanRequirement::NotNeeded
    );
    // Non-positive ratio when ratio branch is reachable requires unbounded count for exact percentage.
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 200, 0.0, 50, 0),
        CircuitBreakerScanRequirement::Unbounded
    );
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 200, -0.1, 50, 0),
        CircuitBreakerScanRequirement::Unbounded
    );
    // Extreme tiny positive ratio overflows exact f64 integer range and falls back to Unbounded.
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 200, 1e-18, 50, 0),
        CircuitBreakerScanRequirement::Unbounded
    );
    // Positive infinity ratio disables ratio branch.
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 200, f64::INFINITY, 50, 0),
        CircuitBreakerScanRequirement::Bounded(51)
    );
    // Overflow on net_deletes + 1 falls back to Unbounded.
    assert_eq!(
        SyncCoordinator::circuit_breaker_scan_requirement(true, 200, 0.15, usize::MAX, 0),
        CircuitBreakerScanRequirement::Unbounded
    );
}

#[test]
fn test_circuit_breaker_scan_requirement_exact_equivalence_across_boundaries() {
    let cases = [
        (false, 200usize, 0.15f64, 500usize, 0usize),
        (true, 200, 0.15, 0, 0),
        (true, 200, 0.15, 1, 0),
        (true, 200, 0.15, 19, 0),
        (true, 200, 0.15, 20, 0),
        (true, 200, 0.15, 49, 0),
        (true, 200, 0.15, 50, 0),
        (true, 200, 0.15, 80, 0),
        (true, 200, 0.15, 200, 0),
        (true, 200, 0.15, 201, 0),
        (true, 200, 0.15, 250, 50),
        (true, 0, 0.15, 1, 0),
        (true, 0, 0.15, 20, 0),
        (true, 5, 0.15, 6, 0),
        (true, 10, 0.15, 10, 0),
        (true, 10, 0.05, 10, 0),
        (true, 15, 0.15, 15, 0),
        (true, 15, 0.14, 15, 0),
        (true, 20, 0.15, 20, 0),
        (true, 30, 0.30, 30, 0),
        (true, 200, 0.0, 50, 0),
        (true, 200, -0.5, 50, 0),
        (true, 200, f64::NAN, 50, 0),
        (true, 200, f64::INFINITY, 50, 0),
        (true, 200, 1.5, 150, 0),
        (true, 200, 1.5, 200, 0),
        (true, 200, f64::from_bits(0.15_f64.to_bits() - 1), 50, 0),
        (true, 200, 0.3, 100, 0),
    ];

    let full_counts = [
        0usize, 1, 10, 19, 20, 21, 25, 49, 50, 51, 99, 100, 101, 133, 134, 135, 150, 151, 199, 200,
        201, 202, 332, 333, 334, 335, 533, 534, 535, 1333, 1334, 1335, 5000,
    ];

    for (enabled, max_count, max_ratio, planned_del, planned_cre) in cases {
        let req = SyncCoordinator::circuit_breaker_scan_requirement(
            enabled,
            max_count,
            max_ratio,
            planned_del,
            planned_cre,
        );
        for &full_count in &full_counts {
            let effective_count = match req {
                CircuitBreakerScanRequirement::NotNeeded => 0,
                CircuitBreakerScanRequirement::Bounded(limit) => full_count.min(limit),
                CircuitBreakerScanRequirement::Unbounded => full_count,
            };
            let expected = SyncCoordinator::should_trigger_circuit_breaker(
                enabled,
                max_count,
                max_ratio,
                planned_del,
                planned_cre,
                full_count,
            );
            let actual = SyncCoordinator::should_trigger_circuit_breaker(
                enabled,
                max_count,
                max_ratio,
                planned_del,
                planned_cre,
                effective_count,
            );
            assert_eq!(
                actual, expected,
                "mismatch for enabled={enabled} max_count={max_count} max_ratio={max_ratio} planned_del={planned_del} planned_cre={planned_cre} full_count={full_count} req={req:?} effective_count={effective_count}"
            );
        }
    }
}

#[test]
fn test_slash_in_drive_node_name_sanitized_like_rclone() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let drive = DriveRecord {
        drive_id: "drv1".into(),
        account_id: "acc1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "pilipili2".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "10".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    let bdb = db.blocking();
    bdb.upsert_drive(&drive).unwrap();
    let nodes = vec![
        CloudNode {
            id: "show1".into(),
            drive_id: "drv1".into(),
            parent_id: "drv1".into(),
            name: "《星球大战：愿景》/第九位绝地武士 (2026)".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "ep1".into(),
            drive_id: "drv1".into(),
            parent_id: "show1".into(),
            name: "《星球大战：愿景》/第九位绝地武士 S01E01.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1000,
            md5_checksum: "m1".into(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    bdb.replace_drive_tree(&drive, &nodes).unwrap();

    let p = bdb.resolve_node_path("ep1").unwrap().unwrap();
    assert_eq!(
        p,
        "/pilipili2/《星球大战：愿景》／第九位绝地武士 (2026)/《星球大战：愿景》／第九位绝地武士 S01E01.mkv"
    );

    let sub = bdb
        .list_subtree_files_with_rel_path("drv1", "drv1")
        .unwrap();
    let (_, rel) = sub.iter().find(|(n, _)| n.id == "ep1").unwrap();
    assert_eq!(
        rel,
        "《星球大战：愿景》／第九位绝地武士 (2026)/《星球大战：愿景》／第九位绝地武士 S01E01.mkv"
    );
}

#[test]
fn test_auto_meta_download_and_upload_concurrency_sizing() {
    // Drive API auto mode follows empirically calibrated Stream x Carrier sizing
    assert_eq!(
        SyncCoordinator::resolve_meta_download_concurrency(0, 1, false, 200),
        16
    );
    assert_eq!(
        SyncCoordinator::resolve_meta_download_concurrency(0, 3, false, 200),
        18
    );
    assert_eq!(
        SyncCoordinator::resolve_meta_download_concurrency(0, 5, false, 200),
        30
    );
    assert_eq!(
        SyncCoordinator::resolve_meta_download_concurrency(0, 10, false, 200),
        48
    );
    assert_eq!(
        SyncCoordinator::resolve_meta_download_concurrency(0, 20, false, 200),
        80
    );
    assert_eq!(
        SyncCoordinator::resolve_meta_download_concurrency(0, 40, false, 200),
        96
    );
    // Never exceeds pending item count
    assert_eq!(
        SyncCoordinator::resolve_meta_download_concurrency(0, 20, false, 3),
        3
    );
    // Local mount auto mode stays gentle at 4 to avoid saturating Rclone VFS
    assert_eq!(
        SyncCoordinator::resolve_meta_download_concurrency(0, 20, true, 100),
        4
    );
    // Explicit manual override honored up to recommended cap, and overridable via cap_override
    assert_eq!(
        SyncCoordinator::resolve_meta_download_concurrency(12, 20, false, 100),
        12
    );
    assert_eq!(
        SyncCoordinator::resolve_meta_download_streams(40, 1, 1, 0, false, 200),
        24
    );
    assert_eq!(
        SyncCoordinator::resolve_meta_download_streams(40, 1, 1, 48, false, 200),
        40
    );
    assert_eq!(
        SyncCoordinator::resolve_meta_download_streams(200, 50, 2, 0, false, 300),
        200
    );
    // Upload / cloud-write streams: single auto=4 (cap 6), 2..3 auto=6, 4+ auto=8 (cap 12), override cap 16
    assert_eq!(
        SyncCoordinator::resolve_meta_upload_concurrency(0, 1, 50),
        4
    );
    assert_eq!(
        SyncCoordinator::resolve_meta_upload_concurrency(0, 2, 50),
        6
    );
    assert_eq!(
        SyncCoordinator::resolve_meta_upload_concurrency(0, 20, 50),
        8
    );
    assert_eq!(
        SyncCoordinator::resolve_meta_upload_concurrency(16, 20, 50),
        12
    );
    assert_eq!(
        SyncCoordinator::resolve_meta_upload_streams(16, 20, 16, 50),
        16
    );
    assert_eq!(SyncCoordinator::resolve_cloud_write_streams(0, 1, false), 4);
    assert_eq!(
        SyncCoordinator::resolve_cloud_write_streams(10, 1, false),
        6
    );
    assert_eq!(SyncCoordinator::resolve_cloud_write_streams(10, 1, true), 8);
    assert_eq!(
        SyncCoordinator::resolve_cloud_write_streams(16, 10, false),
        12
    );
    assert_eq!(
        SyncCoordinator::resolve_cloud_write_streams(16, 10, true),
        16
    );
}

#[test]
fn test_pure_attribute_touch_and_sync_rclone_barrier_rules() {
    let mk_node = |md5: &str, size: i64| CloudNode {
        id: "f1".into(),
        drive_id: "d1".into(),
        parent_id: "p1".into(),
        name: "Ep01.mkv".into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size,
        md5_checksum: md5.into(),
        modified_time: 100,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    // Same path + same md5 + same size => pure permission/attribute touch
    let n_same = mk_node("abc", 1024);
    assert!(is_pure_attribute_touch(
        false,
        Some("/d/Anime/Ep01.mkv"),
        Some("/d/Anime/Ep01.mkv"),
        "abc",
        1024,
        Some(&n_same)
    ));
    // Same path + changed md5 => wash upgrade, NOT pure attribute touch
    let n_wash = mk_node("xyz", 2048);
    assert!(!is_pure_attribute_touch(
        false,
        Some("/d/Anime/Ep01.mkv"),
        Some("/d/Anime/Ep01.mkv"),
        "abc",
        1024,
        Some(&n_wash)
    ));
    // Same path directory touch => skip recursive refresh
    assert!(is_pure_attribute_touch(
        true,
        Some("/d/Anime"),
        Some("/d/Anime"),
        "",
        0,
        None
    ));
    // Moved directory => NOT pure touch
    assert!(!is_pure_attribute_touch(
        true,
        Some("/d/Aniup/Show"),
        Some("/d/Anime/Show"),
        "",
        0,
        None
    ));

    // Outbound webhook + Rclone target should enable sync Rclone barrier even in DirectUrl mode
    let mut cfg = AppConfig::default();
    cfg.rclone_targets.push(RcloneTarget {
        id: "r1".into(),
        name: "r1".into(),
        enabled: true,
        host: "http://127.0.0.1:5572".into(),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 30,
        wait_sync: false,
        regex_mappings: vec![],
        mappings: vec![],
    });
    assert!(!should_use_sync_rclone_barrier(&[], &cfg));
    cfg.outbound_webhooks.push(OutboundWebhookConfig {
        id: "w1".into(),
        name: "symedia".into(),
        enabled: true,
        url: "http://127.0.0.1:8095/webhook".into(),
        format: WebhookFormat::Clouddrive2Compat,
        secret: String::new(),
        clear_secret: false,
        notify_unmatched: true,
        expand_folder_delete: false,
        headers: HashMap::new(),
        custom_body_template: String::new(),
        timeout_seconds: 60,
        path_mappings: vec![],
        regex_mappings: vec![],
    });
    assert!(should_use_sync_rclone_barrier(&[], &cfg));
}

#[test]
fn test_sync_coordinator_join_rel_enforces_root_containment() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("strm_root");
    std::fs::create_dir_all(&base).unwrap();

    for bad in [
        r"..\canary.mkv",
        "../canary.mkv",
        "..",
        ".",
        "a/../../b.mkv",
        "/abs/escape.mkv",
        "foo\0bar.mkv",
    ] {
        assert!(
            SyncCoordinator::join_rel(&base, bad).is_err(),
            "SyncCoordinator::join_rel must reject '{}'",
            bad
        );
    }

    let ok = SyncCoordinator::join_rel(&base, "Anime/Season 1/poster.jpg").unwrap();
    assert_eq!(ok, base.join("Anime").join("Season 1").join("poster.jpg"));
    assert!(ok.starts_with(&base));
}

#[tokio::test]
async fn test_ensure_task_mount_healthy_confines_sign_file_to_allowed_roots() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allowed_dir = tmp.path().join("allowed");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allowed_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let outside_existing = outside_dir.join("secret.txt");
    let inside_existing = allowed_dir.join(".mount_ok");
    let inside_missing = allowed_dir.join(".mount_missing");
    std::fs::write(&outside_existing, b"secret").unwrap();
    std::fs::write(&inside_existing, b"ok").unwrap();

    let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots = vec![crate::models::FileManagerRoot {
        id: "r1".into(),
        name: "Allowed".into(),
        path: allowed_dir.to_string_lossy().to_string(),
    }];
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_allowed_local_roots(vec![allowed_dir.clone()]);

    let mut task = make_test_meta_task("drv_mount", &allowed_dir, &allowed_dir);
    task.id = "t_mount".into();
    task.name = "MountGuardTask".into();
    task.mount_check_group_id = "mc1".into();

    let make_cfg_with_sign = |sign_file: String| {
        let mut c = cfg.clone();
        c.mount_checks = vec![crate::models::CloudStatusRule {
            id: "mc1".into(),
            name: "Mount1".into(),
            enabled: true,
            sign_file,
            sign_file_url: String::new(),
        }];
        c
    };

    // 1. Saved rule pointing to existing file outside allowed roots is rejected
    let out_err = coord
        .ensure_task_mount_healthy(
            &task,
            &make_cfg_with_sign(outside_existing.to_string_lossy().to_string()),
        )
        .await
        .unwrap_err();
    assert!(
        out_err
            .to_string()
            .contains(crate::filemanager::ACCESS_DENIED_PREFIX),
        "expected access denied error, got: {}",
        out_err
    );

    // 2. Saved rule pointing to --data-dir file is rejected
    let data_err = coord
        .ensure_task_mount_healthy(
            &task,
            &make_cfg_with_sign(data_dir.join("strmflow.db").to_string_lossy().to_string()),
        )
        .await
        .unwrap_err();
    assert!(
        data_err
            .to_string()
            .contains(crate::filemanager::ACCESS_DENIED_PREFIX),
        "expected access denied error, got: {}",
        data_err
    );

    // 3. Saved rule pointing to escaping/dangling symlinks (with and without trailing `/`) is rejected
    #[cfg(unix)]
    {
        let escape_link = allowed_dir.join("escape_engine_link");
        let dangling_link = allowed_dir.join("dangling_engine_link");
        std::os::unix::fs::symlink(&outside_existing, &escape_link).unwrap();
        std::os::unix::fs::symlink(outside_dir.join("missing.txt"), &dangling_link).unwrap();
        for bad_link in [
            escape_link.to_string_lossy().to_string(),
            format!("{}/", escape_link.to_string_lossy()),
            format!("{}/", dangling_link.to_string_lossy()),
        ] {
            let esc_err = coord
                .ensure_task_mount_healthy(&task, &make_cfg_with_sign(bad_link.clone()))
                .await
                .unwrap_err();
            assert!(
                esc_err
                    .to_string()
                    .contains(crate::filemanager::ACCESS_DENIED_PREFIX),
                "expected access denied error for '{}', got: {}",
                bad_link,
                esc_err
            );
        }
    }

    // 4. Valid existing sign file inside allowed root succeeds
    coord
        .ensure_task_mount_healthy(
            &task,
            &make_cfg_with_sign(inside_existing.to_string_lossy().to_string()),
        )
        .await
        .unwrap();

    // 5. Valid missing sign file inside allowed root reports dropped mount (not access denied)
    let missing_err = coord
        .ensure_task_mount_healthy(
            &task,
            &make_cfg_with_sign(inside_missing.to_string_lossy().to_string()),
        )
        .await
        .unwrap_err();
    assert!(
        !missing_err
            .to_string()
            .contains(crate::filemanager::ACCESS_DENIED_PREFIX),
        "missing sign file inside allowed root should not be access denied: {}",
        missing_err
    );
    assert!(
        missing_err.to_string().contains("不存在"),
        "expected dropped-mount missing message, got: {}",
        missing_err
    );
}

#[tokio::test]
async fn test_ensure_task_mount_healthy_fails_closed_on_missing_or_disabled_rule() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allowed_dir = tmp.path().join("allowed");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allowed_dir).unwrap();

    let sign_file = allowed_dir.join(".mount_ok");
    std::fs::write(&sign_file, b"ok").unwrap();

    let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.mount_checks = vec![crate::models::CloudStatusRule {
        id: "mc_disabled".into(),
        name: "DisabledMount".into(),
        enabled: false,
        sign_file: sign_file.to_string_lossy().to_string(),
        sign_file_url: String::new(),
    }];
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_allowed_local_roots(vec![allowed_dir.clone()]);

    let mut task = make_test_meta_task("drv_mount_closed", &allowed_dir, &allowed_dir);
    task.id = "t_mount_closed".into();
    task.name = "MountFailClosedTask".into();

    // Empty or whitespace-only mount_check_group_id stays a no-op.
    task.mount_check_group_id = "   ".into();
    coord.ensure_task_mount_healthy(&task, &cfg).await.unwrap();

    // Missing rule id must fail closed with an ERROR MountGuard log.
    task.mount_check_group_id = "mc_nonexistent".into();
    let missing_err = coord
        .ensure_task_mount_healthy(&task, &cfg)
        .await
        .unwrap_err();
    assert!(
        missing_err.to_string().contains("mc_nonexistent"),
        "missing rule error should name rule id, got: {}",
        missing_err
    );
    {
        let logs = coord.log_ring.lock();
        assert!(
            logs.iter().any(|ev| {
                ev.level == "ERROR"
                    && ev.scope == "MountGuard"
                    && ev.message.contains("mc_nonexistent")
            }),
            "expected ERROR MountGuard log for missing rule"
        );
    }

    // Disabled rule id must also fail closed with an ERROR MountGuard log.
    task.mount_check_group_id = "mc_disabled".into();
    let disabled_err = coord
        .ensure_task_mount_healthy(&task, &cfg)
        .await
        .unwrap_err();
    assert!(
        disabled_err.to_string().contains("DisabledMount"),
        "disabled rule error should name rule, got: {}",
        disabled_err
    );
    {
        let logs = coord.log_ring.lock();
        assert!(
            logs.iter().any(|ev| {
                ev.level == "ERROR"
                    && ev.scope == "MountGuard"
                    && ev.message.contains("DisabledMount")
            }),
            "expected ERROR MountGuard log for disabled rule"
        );
    }

    coord.shutdown_log_writer().await;
}

#[test]
fn test_dedupe_and_prune_strm_roots_normalizes_and_drops_descendants() {
    let case_insensitive_os = cfg!(any(windows, target_os = "macos"));
    let pruned = SyncCoordinator::dedupe_and_prune_strm_roots(vec![
        PathBuf::from("/Media/strm/ShowA"),
        PathBuf::from("/Media/strm/"),
        PathBuf::from("/Media/other/../strm"),
        PathBuf::from("/Media/strm2"),
        PathBuf::from(""),
    ]);
    let keys: Vec<String> = pruned
        .iter()
        .map(|p| SyncCoordinator::normalize_strm_dir_key(p))
        .collect();
    if case_insensitive_os {
        assert_eq!(keys, vec!["/media/strm", "/media/strm2"]);
    } else {
        assert_eq!(keys, vec!["/Media/strm", "/Media/strm2"]);
    }

    let win_pruned = SyncCoordinator::dedupe_and_prune_strm_roots(vec![
        PathBuf::from(r"\\?\C:\Media\strm\ShowA"),
        PathBuf::from(r"C:\Media\strm"),
        PathBuf::from(r"C:\Media\strm2"),
        PathBuf::from(r"\\?\UNC\nas\share\strm\sub"),
        PathBuf::from(r"\\nas\share\strm"),
    ]);
    let win_keys: Vec<String> = win_pruned
        .iter()
        .map(|p| SyncCoordinator::normalize_strm_dir_key(p))
        .collect();
    if case_insensitive_os {
        assert_eq!(
            win_keys,
            vec!["c:/media/strm", "c:/media/strm2", "//nas/share/strm"]
        );
    } else {
        assert_eq!(
            win_keys,
            vec!["C:/Media/strm", "C:/Media/strm2", "//nas/share/strm"]
        );
    }

    if case_insensitive_os {
        let case_pruned = SyncCoordinator::dedupe_and_prune_strm_roots(vec![
            PathBuf::from(r"C:\Media\Strm\Sub"),
            PathBuf::from(r"c:\media\strm"),
        ]);
        assert_eq!(case_pruned.len(), 1);

        let posix_case_pruned = SyncCoordinator::dedupe_and_prune_strm_roots(vec![
            PathBuf::from("/Media/Strm/Sub"),
            PathBuf::from("/media/strm"),
        ]);
        assert_eq!(posix_case_pruned.len(), 1);
    }
}

#[tokio::test]
async fn test_rolling_task_delete_window_prunes_expired_entries() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("window.db");
    let db = crate::db::Database::open(&db_path).unwrap();
    let coord = SyncCoordinator::new(
        db,
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let t0 = 1_700_000_000i64;
    let window_secs = crate::engine::INCREMENTAL_DELETE_WINDOW.as_secs() as i64;
    coord.record_task_deletes_at("task_a", 0, t0).await.unwrap();
    assert_eq!(
        coord
            .recent_task_delete_count_at("task_a", t0)
            .await
            .unwrap(),
        0
    );

    coord.record_task_deletes_at("task_a", 7, t0).await.unwrap();
    coord.record_task_deletes_at("task_b", 4, t0).await.unwrap();
    let t1 = t0 + 10 * 60;
    coord.record_task_deletes_at("task_a", 5, t1).await.unwrap();
    assert_eq!(
        coord
            .recent_task_delete_count_at("task_a", t1)
            .await
            .unwrap(),
        12
    );
    assert_eq!(
        coord
            .recent_task_delete_count_at("task_b", t1)
            .await
            .unwrap(),
        4
    );

    coord.shutdown_log_writer().await;

    // Reopening the database on a fresh SyncCoordinator must preserve the active delete ledger.
    let reopened_db = crate::db::Database::open(&db_path).unwrap();
    let restarted_coord = SyncCoordinator::new(
        reopened_db,
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    assert_eq!(
        restarted_coord
            .recent_task_delete_count_at("task_a", t1)
            .await
            .unwrap(),
        12
    );

    // At exactly 15 minutes after t0, the first entry expires while the t1 entry stays active.
    let t2 = t0 + window_secs;
    assert_eq!(
        restarted_coord
            .recent_task_delete_count_at("task_a", t2)
            .await
            .unwrap(),
        5
    );
    assert_eq!(
        restarted_coord
            .recent_task_delete_count_at("task_b", t2)
            .await
            .unwrap(),
        0
    );

    // Once the remaining entry also expires, the window resets to zero.
    let t3 = t1 + window_secs;
    assert_eq!(
        restarted_coord
            .recent_task_delete_count_at("task_a", t3)
            .await
            .unwrap(),
        0
    );

    restarted_coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_resolve_mapping_strm_root_async_colons_and_absolute_paths() {
    let base = Path::new("/Media/strm/Anime");
    assert_eq!(
        SyncCoordinator::resolve_mapping_strm_root_async(base, "Re:Zero").await,
        PathBuf::from("/Media/strm/Anime")
            .join(crate::path_utils::sanitize_local_segment("Re:Zero").as_ref())
    );
    assert_eq!(
        SyncCoordinator::resolve_mapping_strm_root_async(base, "C:/strm").await,
        PathBuf::from("C:/strm")
    );
    assert_eq!(
        SyncCoordinator::resolve_mapping_strm_root_async(base, r"C:\strm").await,
        PathBuf::from(r"C:\strm")
    );
    assert_eq!(
        SyncCoordinator::resolve_mapping_strm_root_async(base, "/strm").await,
        PathBuf::from("/strm")
    );
}

#[test]
fn test_circuit_breaker_exact_threshold_boundaries_and_offset_deletes() {
    // Exact max_delete_count boundary: net == max_delete_count does not trip, net == max + 1 trips.
    assert!(
        SyncCoordinator::should_trigger_circuit_breaker(true, 100, 0.50, 100, 0, 1000).is_none()
    );
    let over_count = SyncCoordinator::should_trigger_circuit_breaker(true, 100, 0.50, 101, 0, 1000)
        .expect("net == max_delete_count + 1 must trip count guard");
    assert_eq!(over_count.reason.as_str(), "count");

    // Creates offsetting deletes keep net deletes at the safe threshold.
    assert!(
        SyncCoordinator::should_trigger_circuit_breaker(true, 100, 0.50, 140, 40, 1000).is_none()
    );
    let net_over = SyncCoordinator::should_trigger_circuit_breaker(true, 100, 0.50, 141, 40, 1000)
        .expect("net 101 > 100 after create offset must trip count guard");
    assert_eq!(net_over.reason.as_str(), "count");

    // Exact wipeout floor boundary: 19/19 stays below 20-file wipeout floor, 20/20 trips wipeout.
    assert!(SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 19, 0, 19).is_none());
    let wipeout_floor = SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 20, 0, 20)
        .expect("20/20 must trip wipeout guard");
    assert_eq!(wipeout_floor.reason.as_str(), "wipeout");

    // Exact ratio boundary: 60 / 400 = 0.15 (not strictly greater), 61 / 400 > 0.15 trips ratio.
    assert!(SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 60, 0, 400).is_none());
    let ratio_over = SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 61, 0, 400)
        .expect("61/400 > 0.15 must trip ratio guard");
    assert_eq!(ratio_over.reason.as_str(), "ratio");
}

#[test]
fn test_coalesce_raw_changes_empty_and_trash_then_recreate() {
    assert!(SyncCoordinator::coalesce_raw_changes(Vec::new()).is_empty());

    let mk_node = |id: &str, name: &str| CloudNode {
        id: id.into(),
        drive_id: "d1".into(),
        parent_id: "p1".into(),
        name: name.into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 2048,
        md5_checksum: "md5_recreated".into(),
        modified_time: 200,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    // File trashed then untrashed/recreated within the same batch keeps the final live state.
    let raw = vec![
        DriveChangeEntry {
            file_id: "f_revive".into(),
            removed_or_trashed: true,
            node: None,
        },
        DriveChangeEntry {
            file_id: "f_other".into(),
            removed_or_trashed: false,
            node: Some(mk_node("f_other", "Other.mkv")),
        },
        DriveChangeEntry {
            file_id: "f_revive".into(),
            removed_or_trashed: false,
            node: Some(mk_node("f_revive", "Revived.mkv")),
        },
    ];
    let out = SyncCoordinator::coalesce_raw_changes(raw);
    assert_eq!(out.len(), 2);
    let revived = out.iter().find(|e| e.file_id == "f_revive").unwrap();
    assert!(!revived.removed_or_trashed);
    assert_eq!(revived.node.as_ref().unwrap().name, "Revived.mkv");
}
