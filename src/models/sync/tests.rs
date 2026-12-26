use super::*;

#[test]
fn drive_record_effective_watch_account_prefers_trimmed_dedicated_id() {
    let mut rec: DriveRecord = serde_json::from_str(
        r#"{
            "drive_id": "drv-1",
            "account_id": "acc-primary",
            "watch_account_id": "  acc-watch  ",
            "drive_name": "Media",
            "is_team_drive": true,
            "start_page_token": "1",
            "watch_channel_id": "",
            "watch_resource_id": "",
            "watch_expiration": null,
            "total_nodes": 0,
            "last_full_sync_at": null,
            "last_inc_sync_at": null
        }"#,
    )
    .expect("DriveRecord should deserialize");
    assert_eq!(rec.effective_watch_account_id(), "acc-watch");

    rec.watch_account_id = "   ".to_string();
    assert_eq!(rec.effective_watch_account_id(), "acc-primary");
}

#[test]
fn sync_task_effective_mappings_uses_explicit_or_fallback() {
    let mut task = SyncTask {
        cloud_monitor_path: String::new(),
        cloud_monitor_folder_id: "root-id".to_string(),
        local_mount_root: "/mnt/gd".to_string(),
        ..SyncTask::default()
    };

    let fallback = task.effective_mappings();
    assert_eq!(fallback.len(), 1);
    assert_eq!(fallback[0].cloud_path, "/");
    assert_eq!(fallback[0].cloud_folder_id, "root-id");
    assert_eq!(fallback[0].local_mount_path, "/mnt/gd");

    task.folder_mappings = vec![
        TaskFolderMapping {
            cloud_path: "   ".to_string(),
            cloud_folder_id: String::new(),
            strm_sub_dir: String::new(),
            local_mount_path: String::new(),
        },
        TaskFolderMapping {
            cloud_path: "/Movies".to_string(),
            cloud_folder_id: "fld-movies".to_string(),
            strm_sub_dir: "Movies".to_string(),
            local_mount_path: "/mnt/gd/Movies".to_string(),
        },
    ];
    let explicit = task.effective_mappings();
    assert_eq!(explicit.len(), 1);
    assert_eq!(explicit[0].cloud_path, "/Movies");
    assert_eq!(explicit[0].strm_sub_dir, "Movies");
}

#[test]
fn format_oversized_meta_reason_formats_mb_and_gb() {
    let mb_msg = format_oversized_meta_reason(2, 150 * 1024 * 1024, 100);
    assert!(mb_msg.contains("2"));
    assert!(mb_msg.contains("100 MB"));
    assert!(mb_msg.contains("150.0 MB"));

    let gb_msg = format_oversized_meta_reason(3, 2 * 1024 * 1024 * 1024, 100);
    assert!(gb_msg.contains("3"));
    assert!(gb_msg.contains("2.00 GB"));
}

#[test]
fn is_truly_zero_byte_file_excludes_dirs_google_docs_and_shortcuts() {
    let base = CloudNode {
        id: "n1".to_string(),
        drive_id: "d1".to_string(),
        parent_id: "p1".to_string(),
        name: "empty.mkv".to_string(),
        mime_type: "video/x-matroska".to_string(),
        is_dir: false,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 0,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    assert!(is_truly_zero_byte_file(&base));

    let mut dir = base.clone();
    dir.is_dir = true;
    assert!(!is_truly_zero_byte_file(&dir));

    let mut doc = base.clone();
    doc.mime_type = "application/vnd.google-apps.document".to_string();
    assert!(!is_truly_zero_byte_file(&doc));

    let mut shortcut = base.clone();
    shortcut.shortcut_target_id = "target-1".to_string();
    assert!(!is_truly_zero_byte_file(&shortcut));

    let mut non_empty = base;
    non_empty.size = 1024;
    assert!(!is_truly_zero_byte_file(&non_empty));
}

#[test]
fn approval_batch_and_breaker_meta_skip_none_fields() {
    let batch = PendingApprovalBatch {
        id: "appr-1".to_string(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: "t1".to_string(),
        ..PendingApprovalBatch::default()
    };
    let json = serde_json::to_string(&batch).expect("PendingApprovalBatch should serialize");
    assert!(json.contains("\"kind\":\"oversized_meta\""));
    assert!(!json.contains("breaker_meta"));

    let meta = CircuitBreakerMeta {
        rule: "count".to_string(),
        source: None,
        ..CircuitBreakerMeta::default()
    };
    let meta_json = serde_json::to_string(&meta).expect("CircuitBreakerMeta should serialize");
    assert!(!meta_json.contains("source"));
}

#[test]
fn cloud_provider_type_db_parsing_display_and_serde_alias() {
    assert_eq!(CloudProviderType::default(), CloudProviderType::GoogleDrive);
    assert_eq!(CloudProviderType::GoogleDrive.as_str(), "google_drive");
    assert_eq!(CloudProviderType::OpenList.as_str(), "open_list");
    assert_eq!(CloudProviderType::GoogleDrive.to_string(), "google_drive");
    assert_eq!(CloudProviderType::OpenList.to_string(), "open_list");

    assert_eq!(
        CloudProviderType::from_db_str("open_list"),
        CloudProviderType::OpenList
    );
    assert_eq!(
        CloudProviderType::from_db_str("  OPEN_LIST  "),
        CloudProviderType::OpenList
    );
    assert_eq!(
        CloudProviderType::from_db_str("OpenList"),
        CloudProviderType::OpenList
    );
    assert_eq!(
        CloudProviderType::from_db_str("google_drive"),
        CloudProviderType::GoogleDrive
    );
    assert_eq!(
        CloudProviderType::from_db_str(""),
        CloudProviderType::GoogleDrive
    );
    assert_eq!(
        CloudProviderType::from_db_str("unknown"),
        CloudProviderType::GoogleDrive
    );

    assert_eq!(
        serde_json::from_str::<CloudProviderType>("\"openlist\"").unwrap(),
        CloudProviderType::OpenList
    );
    assert_eq!(
        serde_json::from_str::<CloudProviderType>("\"open_list\"").unwrap(),
        CloudProviderType::OpenList
    );
    assert_eq!(
        serde_json::from_str::<CloudProviderType>("\"google_drive\"").unwrap(),
        CloudProviderType::GoogleDrive
    );
    assert!(serde_json::from_str::<CloudProviderType>("\"s3\"").is_err());
}

#[test]
fn normalize_openlist_remote_path_handles_slashes_dots_and_traversal() {
    assert_eq!(normalize_openlist_remote_path(""), "/");
    assert_eq!(normalize_openlist_remote_path("   "), "/");
    assert_eq!(normalize_openlist_remote_path("///"), "/");
    assert_eq!(normalize_openlist_remote_path("/./../.."), "/");
    assert_eq!(
        normalize_openlist_remote_path(r"\Movies\Action\"),
        "/Movies/Action"
    );
    assert_eq!(normalize_openlist_remote_path("/a/./b/../c//d/"), "/a/c/d");
    assert_eq!(normalize_openlist_remote_path("/a/../../b"), "/b");
}

#[test]
fn openlist_source_config_sanitized_debug_masked_and_redaction() {
    let empty: OpenListSourceConfig =
        serde_json::from_str("{}").expect("empty OpenListSourceConfig should deserialize");
    assert_eq!(empty, OpenListSourceConfig::default());

    let raw = OpenListSourceConfig {
        host: "  https://alist.example.com:5244/// ".to_string(),
        token: "  tok-secret-123  ".to_string(),
        root_path: r"\Media\..\Movies\".to_string(),
        password: "pwd-secret-456".to_string(),
        qps_limit: 999.0,
        jitter_min_ms: 50_000,
        jitter_max_ms: 100,
        per_page: 0,
        max_depth: 999,
        force_refresh: true,
        prune_unchanged_dirs: true,
    };

    let dbg = format!("{raw:?}");
    assert!(!dbg.contains("tok-secret-123"));
    assert!(!dbg.contains("pwd-secret-456"));
    assert!(dbg.contains(OPENLIST_MASKED_SECRET));

    let empty_dbg = format!("{empty:?}");
    assert!(!empty_dbg.contains(OPENLIST_MASKED_SECRET));

    let clean = raw.sanitized();
    assert_eq!(clean.host, "https://alist.example.com:5244");
    assert_eq!(clean.token, "tok-secret-123");
    assert_eq!(clean.root_path, "/Movies");
    assert_eq!(clean.password, "pwd-secret-456");
    assert_eq!(clean.qps_limit, 20.0);
    assert_eq!(clean.jitter_min_ms, 30_000);
    assert_eq!(clean.jitter_max_ms, 30_000);
    assert_eq!(clean.per_page, 1);
    assert_eq!(clean.max_depth, 64);

    let low_and_nan = OpenListSourceConfig {
        qps_limit: f64::NAN,
        jitter_min_ms: 100,
        jitter_max_ms: 90_000,
        per_page: 900,
        max_depth: 0,
        ..OpenListSourceConfig::default()
    }
    .sanitized();
    assert_eq!(low_and_nan.qps_limit, 1.0);
    assert_eq!(low_and_nan.jitter_max_ms, 60_000);
    assert_eq!(low_and_nan.per_page, 500);
    assert_eq!(low_and_nan.max_depth, 1);

    for invalid_qps in [0.0, -5.0, f64::INFINITY, f64::NEG_INFINITY] {
        let cfg = OpenListSourceConfig {
            qps_limit: invalid_qps,
            ..OpenListSourceConfig::default()
        }
        .sanitized();
        assert_eq!(cfg.qps_limit, 1.0);
    }
    let min_qps = OpenListSourceConfig {
        qps_limit: 0.01,
        ..OpenListSourceConfig::default()
    }
    .sanitized();
    assert_eq!(min_qps.qps_limit, 0.1);

    let masked = clean.masked();
    assert_eq!(masked.token, OPENLIST_MASKED_SECRET);
    assert_eq!(masked.password, OPENLIST_MASKED_SECRET);

    let blank_masked = OpenListSourceConfig {
        token: "   ".to_string(),
        password: String::new(),
        ..OpenListSourceConfig::default()
    }
    .masked();
    assert_eq!(blank_masked.token, "   ");
    assert_eq!(blank_masked.password, "");

    let redacted = clean.redact_secrets_in("err token=tok-secret-123 pwd=pwd-secret-456");
    assert_eq!(redacted, "err token=*** pwd=***");
    assert_eq!(empty.redact_secrets_in("plain text"), "plain text");
}

#[test]
fn openlist_merge_preserving_secrets_enforces_exact_origin_match() {
    let existing = OpenListSourceConfig {
        host: "https://Alist.Example.com:443/".to_string(),
        token: "real-token".to_string(),
        password: "real-password".to_string(),
        ..OpenListSourceConfig::default()
    };

    // Same origin (case-insensitive host + implicit default HTTPS port 443) preserves secrets.
    let same_origin_update = OpenListSourceConfig {
        host: "https://alist.example.com".to_string(),
        token: OPENLIST_MASKED_SECRET.to_string(),
        password: OPENLIST_MASKED_SECRET.to_string(),
        ..OpenListSourceConfig::default()
    };
    let merged = same_origin_update.merge_preserving_secrets(Some(&existing));
    assert_eq!(merged.token, "real-token");
    assert_eq!(merged.password, "real-password");

    // Explicit new secret overwrites; empty string clears.
    let overwrite = OpenListSourceConfig {
        host: "https://alist.example.com".to_string(),
        token: "new-token".to_string(),
        password: String::new(),
        ..OpenListSourceConfig::default()
    }
    .merge_preserving_secrets(Some(&existing));
    assert_eq!(overwrite.token, "new-token");
    assert_eq!(overwrite.password, "");

    // Different host, port, scheme, invalid URL, control chars, or None must clear sentinel.
    for different_host in [
        "https://evil.example.com",
        "https://alist.example.com:8443",
        "http://alist.example.com",
        "ftp://alist.example.com",
        "not-a-url",
        "https://alist.example.com/\x07path",
        "",
    ] {
        let cross = OpenListSourceConfig {
            host: different_host.to_string(),
            token: OPENLIST_MASKED_SECRET.to_string(),
            password: OPENLIST_MASKED_SECRET.to_string(),
            ..OpenListSourceConfig::default()
        }
        .merge_preserving_secrets(Some(&existing));
        assert!(
            cross.token.is_empty() && cross.password.is_empty(),
            "sentinel must be cleared for host {different_host:?}"
        );
    }

    let no_existing = same_origin_update.merge_preserving_secrets(None);
    assert!(no_existing.token.is_empty());
    assert!(no_existing.password.is_empty());
}

#[test]
fn drive_record_openlist_config_parsing_and_redaction() {
    let mut rec: DriveRecord = serde_json::from_str(
        r#"{
            "drive_id": "drv-ol",
            "account_id": "acc-1",
            "drive_name": "OpenList",
            "is_team_drive": false,
            "start_page_token": "",
            "watch_channel_id": "",
            "watch_resource_id": "",
            "watch_expiration": null,
            "total_nodes": 0,
            "last_full_sync_at": null,
            "last_inc_sync_at": null,
            "provider_type": "openlist"
        }"#,
    )
    .expect("DriveRecord should deserialize");
    assert!(rec.is_openlist());
    assert_eq!(rec.pull_concurrency_mode, "auto");
    assert_eq!(rec.provider_config_json, "{}");
    assert_eq!(
        rec.parse_openlist_config().expect("empty {} should parse"),
        OpenListSourceConfig::default()
    );

    rec.provider_config_json = "   ".to_string();
    assert_eq!(
        rec.parse_openlist_config()
            .expect("whitespace should parse to default"),
        OpenListSourceConfig::default()
    );

    rec.provider_config_json =
        r#"{"host":"http://127.0.0.1:5244/","token":"secret-tok","password":"secret-pwd","root_path":"\\Movies"}"#
            .to_string();
    let parsed = rec
        .parse_openlist_config()
        .expect("valid OpenList JSON should parse");
    assert_eq!(parsed.host, "http://127.0.0.1:5244");
    assert_eq!(parsed.root_path, "/Movies");

    let redacted = rec.redacted_for_api();
    assert!(!redacted.provider_config_json.contains("secret-tok"));
    assert!(!redacted.provider_config_json.contains("secret-pwd"));
    assert!(redacted
        .provider_config_json
        .contains(OPENLIST_MASKED_SECRET));

    // Invalid JSON returns Err on parse and leaves redacted_for_api intact without panicking.
    rec.provider_config_json = "{invalid".to_string();
    assert!(rec.parse_openlist_config().is_err());
    assert_eq!(rec.redacted_for_api().provider_config_json, "{invalid");

    // Non-OpenList drives are not modified by redacted_for_api.
    rec.provider_type = CloudProviderType::GoogleDrive;
    rec.provider_config_json = r#"{"token":"keep"}"#.to_string();
    assert!(!rec.is_openlist());
    assert_eq!(
        rec.redacted_for_api().provider_config_json,
        r#"{"token":"keep"}"#
    );
}

#[test]
fn sync_task_defaults_effective_mappings_and_enums() {
    let task: SyncTask = serde_json::from_str("{}").expect("empty SyncTask should deserialize");
    assert!(task.enabled);
    assert_eq!(task.max_delete_count, DEFAULT_MAX_DELETE_COUNT);
    assert_eq!(task.max_delete_ratio, DEFAULT_MAX_DELETE_RATIO);
    assert_eq!(task.strm_mode, StrmMode::Cloud);
    assert_eq!(task.cloud_link_type, CloudLinkType::Cd2);
    assert_eq!(task.meta_download_source, MetaDownloadSource::DriveApi);
    assert_eq!(task.conflict_policy, MetaConflictPolicy::KeepLocal);
    assert_eq!(task.local_only_policy, MetaLocalOnlyPolicy::KeepLocal);
    assert!(task.circuit_breaker_enabled);
    assert!(task.skip_bdmv_fragments);
    assert!(task.download_missing_meta);
    assert!(task.oversized_meta_approval_enabled);

    // Non-empty cloud_monitor_path is preserved on fallback.
    let mut custom_task = SyncTask {
        cloud_monitor_path: "/Anime".to_string(),
        ..SyncTask::default()
    };
    let fallback = custom_task.effective_mappings();
    assert_eq!(fallback.len(), 1);
    assert_eq!(fallback[0].cloud_path, "/Anime");

    // Mapping with empty cloud_path but non-empty local_mount_path is kept.
    custom_task.folder_mappings = vec![TaskFolderMapping {
        cloud_path: "   ".to_string(),
        cloud_folder_id: String::new(),
        strm_sub_dir: "LocalOnly".to_string(),
        local_mount_path: "/mnt/local".to_string(),
    }];
    let local_only = custom_task.effective_mappings();
    assert_eq!(local_only.len(), 1);
    assert_eq!(local_only[0].local_mount_path, "/mnt/local");

    assert_eq!(
        serde_json::from_str::<StrmMode>("\"local\"").unwrap(),
        StrmMode::Local
    );
    assert_eq!(
        serde_json::from_str::<CloudLinkType>("\"fastemby_redia\"").unwrap(),
        CloudLinkType::FastembyRedia
    );
    assert_eq!(
        serde_json::from_str::<MetaDownloadSource>("\"local_mount\"").unwrap(),
        MetaDownloadSource::LocalMount
    );
    assert_eq!(
        serde_json::from_str::<MetaConflictPolicy>("\"newer_wins\"").unwrap(),
        MetaConflictPolicy::NewerWins
    );
    assert_eq!(
        serde_json::from_str::<MetaLocalOnlyPolicy>("\"keep_unless_cloud_deleted\"").unwrap(),
        MetaLocalOnlyPolicy::KeepUnlessCloudDeleted
    );
    assert_eq!(
        serde_json::from_str::<SyncTriggerMode>("\"realtime_webhook\"").unwrap(),
        SyncTriggerMode::RealtimeWebhook
    );
}

#[test]
fn approval_dedupe_execution_and_media_migration_defaults_and_boundaries() {
    let neg_msg = format_oversized_meta_reason(1, -500, 50);
    assert!(neg_msg.contains("0.0 MB"));
    let exact_gb = format_oversized_meta_reason(1, 1024 * 1024 * 1024, 100);
    assert!(exact_gb.contains("1.00 GB"));

    let batch: PendingApprovalBatch =
        serde_json::from_str("{}").expect("empty PendingApprovalBatch should deserialize");
    assert_eq!(batch.kind, ApprovalBatchKind::DeleteCircuitBreaker);
    let item: PendingOversizedMetaItem =
        serde_json::from_str("{}").expect("empty PendingOversizedMetaItem should deserialize");
    assert_eq!(item, PendingOversizedMetaItem::default());

    let dedupe_opts: DriveDedupeOptions =
        serde_json::from_str("{}").expect("empty DriveDedupeOptions should deserialize");
    assert!(dedupe_opts.dry_run);
    assert!(dedupe_opts.merge_duplicate_dirs);
    assert!(dedupe_opts.dedupe_identical_files);
    assert!(dedupe_opts.clean_zero_byte_files);
    assert!(dedupe_opts.clean_empty_dirs);
    assert_eq!(
        dedupe_opts.size_mismatch_policy,
        SizeMismatchPolicy::KeepLargest
    );
    for (variant, expected) in [
        (SizeMismatchPolicy::KeepLargest, "\"keep_largest\""),
        (SizeMismatchPolicy::KeepNewestValid, "\"keep_newest_valid\""),
        (SizeMismatchPolicy::SmartByType, "\"smart_by_type\""),
        (SizeMismatchPolicy::RenameKeepAll, "\"rename_keep_all\""),
        (SizeMismatchPolicy::Skip, "\"skip\""),
    ] {
        assert_eq!(serde_json::to_string(&variant).unwrap(), expected);
        assert_eq!(
            serde_json::from_str::<SizeMismatchPolicy>(expected).unwrap(),
            variant
        );
    }

    assert_eq!(
        serde_json::from_str::<DuplicateStrmPolicy>("\"force_generate\"").unwrap(),
        DuplicateStrmPolicy::ForceGenerate
    );
    let stats: SyncExecutionStats =
        serde_json::from_str("{}").expect("empty SyncExecutionStats should deserialize");
    assert!(!stats.dry_run);
    assert_eq!(stats.strm_created, 0);

    let job: ActiveJob = serde_json::from_str(
        r#"{
            "id": "job-1",
            "kind": "task_sync",
            "target_id": "t-1",
            "target_name": "Movies",
            "action_label": "Sync",
            "phase": "scan",
            "processed": 0,
            "total": null,
            "started_at": "2026-01-01T00:00:00Z"
        }"#,
    )
    .expect("partial ActiveJob should deserialize");
    assert_eq!(job.state, "running");
    assert_eq!(job.elapsed_seconds, 0);
    assert!(!job.can_pause);
    assert!(!job.can_cancel);

    let rule: MediaMigrationRule =
        serde_json::from_str("{}").expect("empty MediaMigrationRule should deserialize");
    assert_eq!(rule, MediaMigrationRule::default());
    assert!(rule.enabled);
    assert_eq!(rule.quiet_days, 7);
    assert_eq!(rule.conflict_policy, "skip_existing");
    assert_eq!(rule.cron_expr, "0 4 * * *");
    assert!(rule.refresh_emby);
    assert!(rule.refresh_rclone);
    assert_eq!(rule.granularity, MediaMigrationGranularity::Series);
    assert_eq!(
        rule.completion_scope,
        MediaMigrationCompletionScope::SeasonEnded
    );
    assert_eq!(
        rule.version_policy,
        MediaMigrationVersionPolicy::AllVersions
    );
    assert_eq!(rule.shared_meta_mode, SharedMetaSyncMode::Copy);
    assert_eq!(rule.execution_mode, MediaMigrationExecutionMode::Approval);

    let override_rec: MediaSeriesOverrideRecord =
        serde_json::from_str("{}").expect("empty MediaSeriesOverrideRecord should deserialize");
    assert_eq!(override_rec, MediaSeriesOverrideRecord::default());
    assert_eq!(override_rec.grouping_mode, "auto");

    let pending_mig: PendingMediaMigrationItem =
        serde_json::from_str("{}").expect("empty PendingMediaMigrationItem should deserialize");
    assert_eq!(pending_mig.conflict_policy, "skip_existing");
    assert!(pending_mig.refresh_emby);
    assert!(pending_mig.refresh_rclone);
    assert_eq!(pending_mig.shared_meta_mode, SharedMetaSyncMode::Copy);
}

#[test]
fn drive_record_debug_redacts_openlist_secrets_and_overlapping_redaction() {
    let overlapping = OpenListSourceConfig {
        token: "abc".to_string(),
        password: "abcdef-secret".to_string(),
        ..OpenListSourceConfig::default()
    };
    let redacted = overlapping.redact_secrets_in("pwd=abcdef-secret tok=abc");
    assert_eq!(redacted, "pwd=*** tok=***");
    assert!(!redacted.contains("def-secret"));

    let mut rec: DriveRecord = serde_json::from_str(
        r#"{
            "drive_id": "drv-ol-dbg",
            "account_id": "acc-1",
            "drive_name": "OpenList",
            "is_team_drive": false,
            "start_page_token": "",
            "watch_channel_id": "",
            "watch_resource_id": "",
            "watch_expiration": null,
            "total_nodes": 0,
            "last_full_sync_at": null,
            "last_inc_sync_at": null,
            "provider_type": "openlist",
            "provider_config_json": "{\"host\":\"https://alist.example.com\",\"token\":\"ol-tok-secret\",\"password\":\"ol-pwd-secret\"}"
        }"#,
    )
    .expect("DriveRecord should deserialize");

    let dbg = format!("{rec:?}");
    assert!(!dbg.contains("ol-tok-secret"));
    assert!(!dbg.contains("ol-pwd-secret"));
    assert!(dbg.contains(OPENLIST_MASKED_SECRET));

    // Malformed OpenList JSON must still be redacted in Debug output.
    rec.provider_config_json = "{\"token\":\"leak-me-not".to_string();
    let malformed_dbg = format!("{rec:?}");
    assert!(!malformed_dbg.contains("leak-me-not"));
    assert!(malformed_dbg.contains("[REDACTED]"));

    // Empty OpenList config stays empty/unmasked in Debug output.
    rec.provider_config_json = "{}".to_string();
    let empty_dbg = format!("{rec:?}");
    assert!(!empty_dbg.contains("[REDACTED]"));
}
