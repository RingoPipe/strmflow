use chrono::{TimeZone, Utc};
use serde_json::json;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use strmflow::db::Database;
use strmflow::drive_role::{
    drive_role_cn_label, drive_role_rank, normalize_drive_role_target, normalize_sa_drive_role,
};
use strmflow::gdrive::GoogleDriveHub;
use strmflow::job_control::JobControl;
use strmflow::metadata_transfer::{
    MetaDownloadItem, MetaDownloadOptions, MetaReadPool, MetaUploadItem, MetaUploadOptions,
    MetaWritePool, MetadataTransferPipeline,
};
use strmflow::models::{
    constant_time_eq, generate_random_password, hash_password, is_password_hashed,
    is_truly_zero_byte_file, mask_email, parse_media_title_and_episode, validate_google_token_uri,
    verify_password, AccountDriveRole, AccountPool, ActiveJob, AlistTarget, AppConfig, AuthConfig,
    CloudLinkType, CloudNode, CloudStatusRule, CustomMessageNotifyConfig, DashboardMediaResp,
    DriveDedupeOptions, DriveRecord, DuplicateSiblingGroup, DuplicateStrmPolicy, EmbyServerConfig,
    EmbyWebhookPluginConfig, GcpProjectBrief, GcpSaCleanupItem, GoogleAccount, GoogleAuthType,
    GoogleGlobalConfig, LoggingConfig, MediaActivityRecord, MetaConflictPolicy, MetaDownloadSource,
    MetaLocalOnlyPolicy, OAuthAppDraft, OrgGroupBrief, OrgGroupCleanupMemberItem,
    OutboundWebhookConfig, PathRule, PoolScheduleStrategy, RcloneTarget, RegexMappingRule,
    SaCleanupReq, SaProvisionRevokeReq, SaProvisionRunReq, ServerConfig, SizeMismatchPolicy,
    StrmDefaultsConfig, StrmMode, SyncExecutionStats, SyncTask, SyncTriggerMode, TaskFolderMapping,
    TelegramChannelConfig, WeChatChannelConfig, WebhookFormat, WorkflowDefinition, WorkflowEdge,
    WorkflowErrorPolicy, WorkflowNode, WorkflowNodeRun, WorkflowRunRecord,
    DEFAULT_GOOGLE_TOKEN_URI, PASSWORD_HASH_PREFIX, TRUSTED_GOOGLE_TOKEN_URIS,
};
use strmflow::path_confinement::join_rel_path;
use strmflow::path_utils::{is_strict_descendant_path, norm_slash_path, parent_slash_path};
use strmflow::strm::{
    file_ext_lower, is_bdmv_or_dvd_fragment, is_excluded_by_keywords, parse_ext_set, parse_keywords,
};

// ============================================================================
// 1. Serde Backward Compatibility, Defaults & Round-Trip Tests
// ============================================================================

#[test]
fn app_config_empty_and_legacy_partial_json_defaults_and_roundtrip() {
    // 1) Completely empty `{}` JSON should materialize all defaults cleanly.
    let empty: AppConfig =
        serde_json::from_str("{}").expect("empty AppConfig JSON must deserialize");
    assert!(empty.auth.enabled);
    assert_eq!(empty.auth.username, "admin");
    assert!(is_password_hashed(&empty.auth.password));
    assert!(!empty.auth.api_token.is_empty());

    assert_eq!(empty.server.public_url, "");
    assert_eq!(empty.server.gd_webhook_path, "/gd-webhook");
    assert!(!empty.server.gd_webhook_secret.is_empty());
    assert!(!empty.server.restrict_to_domain);
    assert!(!empty.server.ssl_enabled);
    assert_eq!(empty.server.debounce_seconds, 5);
    assert_eq!(empty.server.rclone_wait_seconds, 5);
    assert_eq!(empty.server.fallback_poll_minutes, 15);
    assert!(empty.server.metrics_enabled);
    assert_eq!(empty.server.metrics_token, "");
    assert!(empty.server.metrics_loopback_only);
    assert!(!empty.server.block_private_outbound);
    assert!(empty.server.outbound_allowlist.is_empty());

    assert_eq!(empty.google.proxy_url, "");
    assert!((empty.google.qps_limit - 4.0).abs() < f64::EPSILON);
    assert_eq!(empty.google.list_delay_ms, 250);
    assert_eq!(empty.google.personal_drive_alias, "我的云端硬盘");

    assert_eq!(empty.oauth_draft.scope_mode, "readonly");
    assert_eq!(
        empty.oauth_draft.redirect_uri,
        "http://127.0.0.1:8686/api/oauth/callback"
    );
    assert!(empty.oauth_draft.custom_scopes.is_empty());

    assert_eq!(empty.logging.log_level, "info");
    assert!(empty.logging.log_save_enabled);
    assert_eq!(empty.logging.log_dir, "./logs");
    assert_eq!(empty.logging.log_max_size_mb, 10);
    assert!(empty.logging.cleanup_enabled);
    assert_eq!(empty.logging.retention_days, 7);
    assert_eq!(empty.logging.cleanup_cron, "0 3 * * *");

    assert!(!empty.telegram.enabled);
    assert!(empty.telegram.use_google_proxy);
    assert!(empty.telegram.notify_realtime_strm);
    assert!(empty.telegram.notify_sync_task);
    assert!(empty.telegram.notify_circuit_breaker);
    assert!(empty.telegram.notify_emby_event);

    assert!(!empty.wechat.enabled);
    assert_eq!(empty.wechat.mode, "app");
    assert_eq!(empty.wechat.touser, "@all");
    assert_eq!(empty.wechat.proxy_url, "https://qyapi.weixin.qq.com");
    assert!(empty.wechat.notify_sync_task);

    assert!(!empty.custom_notify.enabled);
    assert_eq!(empty.custom_notify.method, "POST");
    assert!(empty.custom_notify.body_template.contains("{{title}}"));

    assert!(empty.emby_webhook.push_library_new_to_notify);
    assert!(!empty.emby_webhook.sync_delete_enabled);
    assert!(!empty.emby_webhook.callback_secret.is_empty());

    assert_eq!(
        empty.strm_defaults.default_strm_output_root,
        "./strm_output"
    );
    assert_eq!(empty.strm_defaults.default_strm_mode, StrmMode::Cloud);
    assert_eq!(
        empty.strm_defaults.default_cloud_link_type,
        CloudLinkType::Cd2
    );
    assert_eq!(
        empty.strm_defaults.default_cloud_base_url,
        "http://127.0.0.1:19798"
    );
    assert_eq!(empty.strm_defaults.default_min_video_size_mb, 10);
    assert!(empty.strm_defaults.default_strm_exts.contains(".mkv"));
    assert!(empty.strm_defaults.default_meta_exts.contains(".nfo"));
    assert!(empty
        .strm_defaults
        .default_upload_whitelist
        .contains(".ass"));
    assert!(empty.mount_checks.is_empty());
    assert!(empty.rclone_shared_mappings.is_empty());
    assert!(empty.rclone_targets.is_empty());
    assert!(empty.alist_targets.is_empty());
    assert!(empty.emby_servers.is_empty());
    assert!(empty.outbound_webhooks.is_empty());
    assert!(empty.file_manager_roots.is_empty());

    // 2) Partial/legacy payload preserving custom fields while filling missing defaults.
    let partial = json!({
        "server": {
            "public_url": "https://media.example.org",
            "gd_webhook_path": "/hooks/drive",
            "gd_webhook_secret": "fixed-secret",
            "outbound_allowlist": ["10.0.0.0/8", "emby.internal"]
        },
        "google": {
            "proxy_url": "http://127.0.0.1:7890",
            "qps_limit": 8.5
        },
        "oauth_draft": {
            "client_id": "cid-123",
            "custom_scopes": ["https://www.googleapis.com/auth/drive.readonly"]
        },
        "mount_checks": [
            { "id": "mc-1", "name": "Rclone Root", "enabled": true }
        ],
        "strm_defaults": {
            "default_strm_output_root": "/Media/STRM",
            "default_min_video_size_mb": 25
        },
        "file_manager_roots": [
            { "id": "fm-1", "name": "Media", "path": "/Media" }
        ]
    });

    let cfg: AppConfig =
        serde_json::from_value(partial).expect("partial AppConfig must deserialize");
    assert_eq!(cfg.server.public_url, "https://media.example.org");
    assert_eq!(cfg.server.gd_webhook_path, "/hooks/drive");
    assert_eq!(cfg.server.gd_webhook_secret, "fixed-secret");
    assert_eq!(cfg.server.debounce_seconds, 5);
    assert!(cfg.server.metrics_enabled);
    assert_eq!(
        cfg.server.outbound_allowlist,
        vec!["10.0.0.0/8".to_string(), "emby.internal".to_string()]
    );
    assert_eq!(cfg.google.proxy_url, "http://127.0.0.1:7890");
    assert!((cfg.google.qps_limit - 8.5).abs() < f64::EPSILON);
    assert_eq!(cfg.google.list_delay_ms, 250);
    assert_eq!(cfg.oauth_draft.client_id, "cid-123");
    assert_eq!(cfg.oauth_draft.scope_mode, "readonly");
    assert_eq!(cfg.mount_checks.len(), 1);
    assert!(cfg.mount_checks[0].sign_file.is_empty());
    assert!(cfg.mount_checks[0].sign_file_url.is_empty());
    assert_eq!(cfg.strm_defaults.default_strm_output_root, "/Media/STRM");
    assert_eq!(cfg.strm_defaults.default_min_video_size_mb, 25);
    assert_eq!(cfg.file_manager_roots.len(), 1);

    // 3) Full round-trip without data loss.
    let encoded = serde_json::to_string(&cfg).expect("serialize AppConfig");
    let decoded: AppConfig = serde_json::from_str(&encoded).expect("deserialize AppConfig");
    assert_eq!(decoded.server.public_url, cfg.server.public_url);
    assert_eq!(
        decoded.server.outbound_allowlist,
        cfg.server.outbound_allowlist
    );
    assert_eq!(decoded.google.proxy_url, cfg.google.proxy_url);
    assert!((decoded.google.qps_limit - cfg.google.qps_limit).abs() < f64::EPSILON);
    assert_eq!(
        decoded.oauth_draft.custom_scopes,
        cfg.oauth_draft.custom_scopes
    );
    assert_eq!(decoded.file_manager_roots[0].path, "/Media");
    assert_eq!(decoded.auth.api_token, cfg.auth.api_token);
}

#[test]
fn google_global_config_and_subconfigs_empty_defaults_and_roundtrip() {
    let g_empty: GoogleGlobalConfig =
        serde_json::from_str("{}").expect("empty GoogleGlobalConfig must deserialize");
    assert!(g_empty.proxy_url.is_empty());
    assert!((g_empty.qps_limit - 4.0).abs() < f64::EPSILON);
    assert_eq!(g_empty.list_delay_ms, 250);
    assert_eq!(g_empty.personal_drive_alias, "我的云端硬盘");

    let g_partial: GoogleGlobalConfig = serde_json::from_value(json!({
        "personal_drive_alias": "My Drive"
    }))
    .expect("partial GoogleGlobalConfig must deserialize");
    assert_eq!(g_partial.personal_drive_alias, "My Drive");
    assert!((g_partial.qps_limit - 4.0).abs() < f64::EPSILON);
    assert_eq!(g_partial.list_delay_ms, 250);

    let g_rt: GoogleGlobalConfig =
        serde_json::from_str(&serde_json::to_string(&g_partial).unwrap()).unwrap();
    assert_eq!(g_rt.personal_drive_alias, "My Drive");
    assert_eq!(g_rt.list_delay_ms, 250);

    let strm_defaults: StrmDefaultsConfig =
        serde_json::from_str("{}").expect("empty StrmDefaultsConfig must deserialize");
    assert_eq!(strm_defaults.default_strm_output_root, "./strm_output");
    assert_eq!(strm_defaults.default_strm_mode, StrmMode::Cloud);
    assert_eq!(strm_defaults.default_cloud_link_type, CloudLinkType::Cd2);
    assert_eq!(strm_defaults.default_exclude_keywords, "sample;预告;@eaDir");

    let oauth_draft: OAuthAppDraft =
        serde_json::from_str("{}").expect("empty OAuthAppDraft must deserialize");
    assert_eq!(oauth_draft.scope_mode, "readonly");
    assert_eq!(
        oauth_draft.redirect_uri,
        "http://127.0.0.1:8686/api/oauth/callback"
    );

    let server: ServerConfig = serde_json::from_value(json!({
        "public_url": "",
        "gd_webhook_path": "/gd-webhook",
        "gd_webhook_secret": "s"
    }))
    .expect("minimal ServerConfig must deserialize");
    assert_eq!(server.debounce_seconds, 5);
    assert_eq!(server.rclone_wait_seconds, 5);
    assert_eq!(server.fallback_poll_minutes, 15);
    assert!(server.metrics_enabled);
    assert!(server.metrics_loopback_only);
    assert!(!server.block_private_outbound);

    let logging = LoggingConfig::default();
    let logging_rt: LoggingConfig =
        serde_json::from_str(&serde_json::to_string(&logging).unwrap()).unwrap();
    assert_eq!(logging_rt.log_level, "info");
    assert_eq!(logging_rt.retention_days, 7);
    assert_eq!(logging_rt.cleanup_cron, "0 3 * * *");
}

#[test]
fn integration_configs_defaults_skip_serializing_and_roundtrip() {
    let tg: TelegramChannelConfig =
        serde_json::from_str("{}").expect("empty TelegramChannelConfig must deserialize");
    assert!(!tg.enabled);
    assert!(tg.use_google_proxy);
    assert!(tg.notify_realtime_strm);
    assert!(tg.notify_sync_task);
    assert!(tg.notify_circuit_breaker);
    assert!(tg.notify_emby_event);
    let tg_rt: TelegramChannelConfig =
        serde_json::from_str(&serde_json::to_string(&tg).unwrap()).unwrap();
    assert_eq!(tg_rt.use_google_proxy, tg.use_google_proxy);

    let wc: WeChatChannelConfig =
        serde_json::from_str("{}").expect("empty WeChatChannelConfig must deserialize");
    assert!(!wc.enabled);
    assert_eq!(wc.mode, "app");
    assert_eq!(wc.touser, "@all");
    assert_eq!(wc.proxy_url, "https://qyapi.weixin.qq.com");
    assert!(wc.notify_emby_event);

    let custom: CustomMessageNotifyConfig =
        serde_json::from_str("{}").expect("empty CustomMessageNotifyConfig must deserialize");
    assert!(!custom.enabled);
    assert_eq!(custom.method, "POST");
    assert!(custom.headers.is_empty());
    assert!(custom.body_template.contains("{{content}}"));

    // RcloneTarget: clear_password skipped when false, serialized when true
    let mut rclone: RcloneTarget = serde_json::from_value(json!({
        "id": "rc-1",
        "name": "Rclone",
        "enabled": true,
        "host": "http://127.0.0.1:5572"
    }))
    .expect("minimal RcloneTarget must deserialize");
    assert_eq!(rclone.endpoint, "/vfs/refresh");
    assert_eq!(rclone.timeout_seconds, 60);
    assert!(rclone.wait_sync);
    assert!(!rclone.clear_password);
    assert!(serde_json::to_value(&rclone)
        .unwrap()
        .get("clear_password")
        .is_none());
    rclone.clear_password = true;
    assert_eq!(
        serde_json::to_value(&rclone)
            .unwrap()
            .get("clear_password")
            .and_then(|v| v.as_bool()),
        Some(true)
    );

    let alist: AlistTarget = serde_json::from_value(json!({
        "id": "al-1",
        "name": "Alist",
        "enabled": true,
        "host": "http://127.0.0.1:5244",
        "mappings": [{ "from_prefix": "/a", "to_prefix": "/b" }],
        "regex_mappings": [{ "regex": "^/x", "replacement": "/y" }]
    }))
    .expect("minimal AlistTarget must deserialize");
    assert_eq!(alist.timeout_seconds, 60);
    assert_eq!(alist.mappings.len(), 1);
    assert_eq!(alist.regex_mappings.len(), 1);
    let alist_rt: AlistTarget =
        serde_json::from_str(&serde_json::to_string(&alist).unwrap()).unwrap();
    assert_eq!(alist_rt.mappings[0].to_prefix, "/b");
    assert_eq!(alist_rt.regex_mappings[0].replacement, "/y");

    let emby: EmbyServerConfig = serde_json::from_value(json!({
        "id": "emby-1",
        "name": "Emby",
        "enabled": true,
        "host": "http://127.0.0.1:8096",
        "api_key": "secret-key"
    }))
    .expect("minimal EmbyServerConfig must deserialize");
    assert_eq!(emby.time_delay, 1);
    assert!(emby.public_host.is_empty());
    assert!(emby.refresh_on_strm);
    assert!(emby.refresh_on_metadata);
    assert!(emby.refresh_on_wash);
    assert!(emby.path_mappings.is_empty());

    let emby_wh = EmbyWebhookPluginConfig::default();
    let emby_wh_rt: EmbyWebhookPluginConfig =
        serde_json::from_str(&serde_json::to_string(&emby_wh).unwrap()).unwrap();
    assert_eq!(emby_wh_rt.callback_secret, emby_wh.callback_secret);
    assert!(emby_wh_rt.push_library_new_to_notify);
    assert!(!emby_wh_rt.sync_delete_enabled);

    // OutboundWebhookConfig: all formats + clear_secret skip_serializing_if
    for (raw_fmt, expected_fmt) in [
        ("native_json", WebhookFormat::NativeJson),
        ("clouddrive2_compat", WebhookFormat::Clouddrive2Compat),
        ("custom_template", WebhookFormat::CustomTemplate),
    ] {
        let mut hook: OutboundWebhookConfig = serde_json::from_value(json!({
            "id": "wh-1",
            "name": "Hook",
            "enabled": true,
            "url": "https://example.com/hook",
            "format": raw_fmt
        }))
        .expect("minimal OutboundWebhookConfig must deserialize");
        assert_eq!(hook.format, expected_fmt);
        assert_eq!(hook.timeout_seconds, 60);
        assert!(hook.notify_unmatched);
        assert!(!hook.expand_folder_delete);
        assert!(!hook.clear_secret);
        assert!(serde_json::to_value(&hook)
            .unwrap()
            .get("clear_secret")
            .is_none());
        hook.clear_secret = true;
        assert_eq!(
            serde_json::to_value(&hook)
                .unwrap()
                .get("clear_secret")
                .and_then(|v| v.as_bool()),
            Some(true)
        );
    }

    let rule: CloudStatusRule = serde_json::from_value(json!({
        "id": "r1",
        "name": "Check",
        "enabled": false
    }))
    .expect("minimal CloudStatusRule must deserialize");
    assert!(rule.sign_file.is_empty());
    assert!(rule.sign_file_url.is_empty());

    let _ = PathRule {
        from_prefix: "/src".into(),
        to_prefix: "/dst".into(),
    };
    let _ = RegexMappingRule {
        regex: "^/src".into(),
        replacement: "/dst".into(),
    };
}

#[test]
fn sync_task_drive_record_and_sync_enums_defaults_and_roundtrip() {
    // Minimal legacy SyncTask JSON
    let mut task: SyncTask = serde_json::from_value(json!({
        "id": "task-1",
        "name": "Movies",
        "drive_id": "drv-1",
        "cloud_monitor_path": "/Movies",
        "cloud_monitor_folder_id": "fld-movies",
        "strm_output_dir": "/Media/Movies",
        "strm_mode": "cloud",
        "cloud_link_type": "cd2",
        "meta_download_source": "drive_api",
        "conflict_policy": "cloud_overwrite",
        "local_only_policy": "keep_local",
        "last_run_at": null,
        "last_status": "idle"
    }))
    .expect("minimal SyncTask must deserialize");

    assert!(task.enabled);
    assert_eq!(task.num_threads, 0);
    assert_eq!(task.meta_download_cap, 0);
    assert_eq!(task.meta_upload_streams, 0);
    assert_eq!(task.meta_upload_cap, 0);
    assert!(task.skip_bdmv_fragments);
    assert!(!task.force_overwrite_strm);
    assert!(task.download_missing_meta);
    assert!(task.enable_paired_orphan_gc);
    assert!(!task.protect_subtitles_on_delete);
    assert!(task.clean_empty_folders);
    assert!(task.direct_folder_delete_fastpath);
    assert!(task.circuit_breaker_enabled);
    assert_eq!(task.max_delete_count, 200);
    assert!((task.max_delete_ratio - 0.15).abs() < f64::EPSILON);
    assert!(task.strm_exts.contains(".mkv"));
    assert!(task.meta_exts.contains(".nfo"));
    assert!(task.upload_meta_whitelist.contains(".srt"));

    // effective_mappings: fallback to single-folder fields
    let fallback = task.effective_mappings();
    assert_eq!(fallback.len(), 1);
    assert_eq!(fallback[0].cloud_path, "/Movies");
    assert_eq!(fallback[0].cloud_folder_id, "fld-movies");

    // Empty cloud_monitor_path falls back to "/"
    task.cloud_monitor_path = "   ".to_string();
    assert_eq!(task.effective_mappings()[0].cloud_path, "/");

    // Explicit folder_mappings filters blank entries
    task.folder_mappings = vec![
        TaskFolderMapping::default(),
        TaskFolderMapping {
            cloud_path: "/Series".to_string(),
            cloud_folder_id: "fld-series".to_string(),
            strm_sub_dir: "Series".to_string(),
            local_mount_path: "/mnt/series".to_string(),
        },
    ];
    let effective = task.effective_mappings();
    assert_eq!(effective.len(), 1);
    assert_eq!(effective[0].cloud_path, "/Series");
    assert_eq!(effective[0].strm_sub_dir, "Series");

    // Round-trip SyncTask
    let task_rt: SyncTask = serde_json::from_str(&serde_json::to_string(&task).unwrap()).unwrap();
    assert_eq!(task_rt.id, task.id);
    assert_eq!(task_rt.strm_mode, StrmMode::Cloud);
    assert_eq!(task_rt.cloud_link_type, CloudLinkType::Cd2);
    assert_eq!(task_rt.meta_download_source, MetaDownloadSource::DriveApi);
    assert_eq!(task_rt.conflict_policy, MetaConflictPolicy::CloudOverwrite);
    assert_eq!(task_rt.local_only_policy, MetaLocalOnlyPolicy::KeepLocal);
    assert_eq!(task_rt.folder_mappings.len(), 2);

    // Enum snake_case serde round-trips
    for mode in [
        SyncTriggerMode::FullTree,
        SyncTriggerMode::FullLocal,
        SyncTriggerMode::IncrementalApi,
        SyncTriggerMode::RealtimeWebhook,
    ] {
        let s = serde_json::to_string(&mode).unwrap();
        assert_eq!(serde_json::from_str::<SyncTriggerMode>(&s).unwrap(), mode);
    }
    for policy in [
        SizeMismatchPolicy::KeepLargest,
        SizeMismatchPolicy::KeepNewestValid,
        SizeMismatchPolicy::SmartByType,
        SizeMismatchPolicy::RenameKeepAll,
        SizeMismatchPolicy::Skip,
    ] {
        let s = serde_json::to_string(&policy).unwrap();
        assert_eq!(
            serde_json::from_str::<SizeMismatchPolicy>(&s).unwrap(),
            policy
        );
    }
    assert_eq!(
        serde_json::from_str::<DuplicateStrmPolicy>("\"force_generate\"").unwrap(),
        DuplicateStrmPolicy::ForceGenerate
    );
    assert_eq!(DuplicateStrmPolicy::default(), DuplicateStrmPolicy::Skip);

    // DriveRecord partial defaults + effective_watch_account_id
    let mut drv: DriveRecord = serde_json::from_value(json!({
        "drive_id": "drv-1",
        "account_id": "acc-main",
        "drive_name": "Shared",
        "is_team_drive": true,
        "start_page_token": "99",
        "watch_channel_id": "",
        "watch_resource_id": "",
        "watch_expiration": null,
        "total_nodes": 10,
        "last_full_sync_at": null,
        "last_inc_sync_at": null
    }))
    .expect("minimal DriveRecord must deserialize");
    assert_eq!(drv.pull_concurrency_mode, "auto");
    assert_eq!(drv.pull_concurrency, 0);
    assert_eq!(drv.pull_stream_cap, 0);
    assert!(drv.pull_calibrated_at.is_none());
    assert_eq!(drv.effective_watch_account_id(), "acc-main");
    drv.watch_account_id = "  acc-sa-watch  ".to_string();
    assert_eq!(drv.effective_watch_account_id(), "acc-sa-watch");

    // DriveDedupeOptions, DuplicateSiblingGroup, SyncExecutionStats, ActiveJob
    let dedupe: DriveDedupeOptions = serde_json::from_str("{}").unwrap();
    assert!(dedupe.dry_run);
    assert!(dedupe.merge_duplicate_dirs);
    assert!(dedupe.dedupe_identical_files);
    assert_eq!(dedupe.size_mismatch_policy, SizeMismatchPolicy::KeepLargest);
    assert!(dedupe.clean_zero_byte_files);
    assert!(dedupe.clean_empty_dirs);
    assert_eq!(dedupe.concurrency, 0);
    assert!(!dedupe.allow_over_cap);

    let dup_group: DuplicateSiblingGroup = serde_json::from_value(json!({
        "drive_id": "drv-1",
        "parent_id": "p1",
        "parent_path": "/Movies",
        "name": "Dune.mkv",
        "is_dir": false,
        "count": 2,
        "node_ids": ["n1", "n2"]
    }))
    .expect("minimal DuplicateSiblingGroup must deserialize");
    assert!(dup_group.conflict_kind.is_empty());
    assert!(dup_group.nodes.is_empty());

    let stats: SyncExecutionStats = serde_json::from_value(json!({
        "task_id": "t1",
        "task_name": "Movies",
        "mode": "full_tree",
        "dry_run": true,
        "duration_ms": 50,
        "strm_created": 1,
        "strm_updated": 0,
        "strm_deleted": 0,
        "folders_fast_deleted": 0,
        "meta_downloaded": 0,
        "meta_uploaded": 0,
        "meta_deleted_or_gc": 0,
        "duplicate_siblings_spared": 0,
        "wash_upgrades_refreshed": 0,
        "circuit_breaker_triggered": false,
        "pending_approval_id": null
    }))
    .expect("minimal SyncExecutionStats must deserialize");
    assert_eq!(stats.duplicate_conflicts_skipped, 0);
    assert!(stats.duplicate_conflicts.is_empty());
    assert!(stats.sample_actions.is_empty());
    assert!(stats.errors.is_empty());

    let job: ActiveJob = serde_json::from_value(json!({
        "id": "job-1",
        "kind": "task_sync",
        "target_id": "t1",
        "target_name": "Movies",
        "action_label": "Sync",
        "phase": "scanning",
        "processed": 0,
        "total": null,
        "started_at": "2026-01-01T00:00:00Z"
    }))
    .expect("minimal ActiveJob must deserialize");
    assert_eq!(job.state, "running");
    assert_eq!(job.elapsed_seconds, 0);
    assert!(!job.can_pause);
    assert!(!job.can_cancel);

    // is_truly_zero_byte_file edge cases
    let base_node = CloudNode {
        id: "n1".into(),
        drive_id: "d1".into(),
        parent_id: "p1".into(),
        name: "empty.mkv".into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 0,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    assert!(is_truly_zero_byte_file(&base_node));

    let mut dir_node = base_node.clone();
    dir_node.is_dir = true;
    assert!(!is_truly_zero_byte_file(&dir_node));

    let mut sized_node = base_node.clone();
    sized_node.size = 1;
    assert!(!is_truly_zero_byte_file(&sized_node));

    let mut gdoc_node = base_node.clone();
    gdoc_node.mime_type = "application/vnd.google-apps.spreadsheet".into();
    assert!(!is_truly_zero_byte_file(&gdoc_node));

    let mut shortcut_node = base_node;
    shortcut_node.shortcut_target_id = "target-id".into();
    assert!(!is_truly_zero_byte_file(&shortcut_node));
}

#[test]
fn workflow_models_empty_partial_defaults_and_roundtrip() {
    let empty_wf: WorkflowDefinition =
        serde_json::from_str("{}").expect("empty WorkflowDefinition must deserialize");
    assert!(empty_wf.id.is_empty());
    assert!(empty_wf.enabled);
    assert!(empty_wf.nodes.is_empty());
    assert!(empty_wf.edges.is_empty());
    assert!(empty_wf.last_run_at.is_none());

    let partial_wf: WorkflowDefinition = serde_json::from_value(json!({
        "id": "wf-1",
        "name": "Nightly Sync",
        "nodes": [
            {
                "id": "n1",
                "kind": "trigger_cron",
                "label": "Cron",
                "x": 100.0,
                "y": 50.0
            },
            {
                "id": "n2",
                "kind": "task_sync",
                "label": "Sync",
                "x": 300.0,
                "y": 50.0,
                "on_error": "continue",
                "config": { "task_id": "t1" }
            }
        ],
        "edges": [
            { "id": "e1", "source": "n1", "target": "n2" }
        ]
    }))
    .expect("partial WorkflowDefinition must deserialize");

    assert!(partial_wf.enabled);
    let n1: &WorkflowNode = &partial_wf.nodes[0];
    assert_eq!(n1.on_error, WorkflowErrorPolicy::Stop);
    assert!(n1.config.is_null());
    assert_eq!(partial_wf.nodes[1].on_error, WorkflowErrorPolicy::Continue);
    let e1: &WorkflowEdge = &partial_wf.edges[0];
    assert_eq!(e1.source_port, "out");

    let wf_rt: WorkflowDefinition =
        serde_json::from_str(&serde_json::to_string(&partial_wf).unwrap()).unwrap();
    assert_eq!(wf_rt.id, "wf-1");
    assert_eq!(wf_rt.nodes.len(), 2);
    assert_eq!(wf_rt.edges[0].source_port, "out");
    assert_eq!(wf_rt.nodes[1].config["task_id"], "t1");

    let node_run: WorkflowNodeRun = serde_json::from_value(json!({
        "node_id": "n1",
        "label": "Cron",
        "kind": "trigger_cron",
        "status": "success",
        "duration_ms": 12,
        "summary": "ok"
    }))
    .expect("minimal WorkflowNodeRun must deserialize");
    assert!(node_run.error.is_none());
    assert!(node_run.branch_taken.is_none());
    assert_eq!(node_run.strm_created, 0);
    assert_eq!(node_run.strm_deleted, 0);
    assert_eq!(node_run.changed_count, 0);

    let run_rec: WorkflowRunRecord = serde_json::from_value(json!({
        "id": "run-1",
        "workflow_id": "wf-1",
        "workflow_name": "Nightly Sync",
        "trigger_source": "manual",
        "status": "success",
        "started_at": "2026-01-01T00:00:00Z",
        "duration_ms": 250
    }))
    .expect("minimal WorkflowRunRecord must deserialize");
    assert!(run_rec.node_runs.is_empty());
    assert!(run_rec.summary.is_empty());
}

#[test]
fn google_sa_and_media_models_defaults_validation_and_helpers() {
    // GoogleAccount OAuth aliases + ServiceAccount + token_uri validation
    for raw_type in ["oauth", "o_auth", "oauth2"] {
        let acc: GoogleAccount = serde_json::from_value(json!({
            "id": "acc-1",
            "name": "Primary",
            "email": "user@example.com",
            "auth_type": raw_type,
            "created_at": "2026-01-01T00:00:00Z"
        }))
        .expect("OAuth alias must deserialize");
        assert_eq!(acc.auth_type, GoogleAuthType::OAuth);
        assert!(!acc.is_service_account());
        assert!(acc.enabled);
        assert!(acc.read_only_lock);
        assert_eq!(acc.effective_token_uri(), DEFAULT_GOOGLE_TOKEN_URI);
    }

    let sa_acc: GoogleAccount = serde_json::from_value(json!({
        "id": "sa-1",
        "name": "SA",
        "email": "bot@proj.iam.gserviceaccount.com",
        "auth_type": "service_account",
        "sa_token_uri": "  https://accounts.google.com/o/oauth2/token  ",
        "created_at": "2026-01-01T00:00:00Z"
    }))
    .expect("ServiceAccount must deserialize");
    assert!(sa_acc.is_service_account());
    assert_eq!(
        sa_acc.effective_token_uri(),
        "https://accounts.google.com/o/oauth2/token"
    );

    assert_eq!(
        validate_google_token_uri("").unwrap(),
        DEFAULT_GOOGLE_TOKEN_URI
    );
    assert_eq!(
        validate_google_token_uri("   ").unwrap(),
        DEFAULT_GOOGLE_TOKEN_URI
    );
    for trusted in TRUSTED_GOOGLE_TOKEN_URIS {
        assert_eq!(validate_google_token_uri(trusted).unwrap(), *trusted);
    }
    assert!(validate_google_token_uri("https://attacker.invalid/token").is_err());
    assert!(validate_google_token_uri("http://oauth2.googleapis.com/token").is_err());

    // AccountPool & AccountDriveRole
    let pool: AccountPool = serde_json::from_value(json!({
        "id": "pool-1",
        "name": "Workers",
        "created_at": "2026-01-01T00:00:00Z"
    }))
    .expect("minimal AccountPool must deserialize");
    assert_eq!(pool.strategy, PoolScheduleStrategy::LeastInflight);
    assert_eq!(pool.max_concurrency, 4);
    assert_eq!(pool.cooldown_base_secs, 15);
    assert!(pool.account_ids.is_empty());

    let role: AccountDriveRole = serde_json::from_value(json!({
        "account_id": "acc-1",
        "drive_id": "drv-1",
        "role": "viewer",
        "checked_at": "2026-01-01T00:00:00Z"
    }))
    .expect("minimal AccountDriveRole must deserialize");
    assert!(!role.can_read);
    assert!(!role.can_upload);
    assert!(!role.can_trash_move);
    assert!(role.error.is_empty());

    // SA request/response models
    let prov_req: SaProvisionRunReq =
        serde_json::from_str("{}").expect("empty SaProvisionRunReq must deserialize");
    assert!(!prov_req.generate_sas);
    assert!(prov_req.read_only_lock);
    assert!(prov_req.create_group_if_missing);
    assert!(prov_req.grant_group_to_drives);

    let revoke_req: SaProvisionRevokeReq = serde_json::from_value(json!({
        "drive_admin_account_id": "admin-1",
        "drive_ids": ["drv-1"]
    }))
    .expect("minimal SaProvisionRevokeReq must deserialize");
    assert!(revoke_req.dry_run);
    assert!(revoke_req.pool_id.is_empty());

    let cleanup_req: SaCleanupReq =
        serde_json::from_str("{}").expect("empty SaCleanupReq must deserialize");
    assert!(cleanup_req.dry_run);
    assert!(!cleanup_req.revoke_drive_permissions);
    assert!(!cleanup_req.delete_gcp_sas);
    assert!(!cleanup_req.delete_local_sas);
    assert!(!cleanup_req.delete_pool);

    let proj: GcpProjectBrief = serde_json::from_value(json!({
        "project_id": "p1",
        "name": "Proj",
        "lifecycle_state": "ACTIVE"
    }))
    .unwrap();
    assert!(proj.existing_sa_count.is_none());
    assert!(proj.drive_api_enabled.is_none());

    let grp: OrgGroupBrief = serde_json::from_value(json!({
        "email": "sa@example.com",
        "name": "SA Group"
    }))
    .unwrap();
    assert!(grp.direct_members_count.is_none());

    let member_item: OrgGroupCleanupMemberItem = serde_json::from_value(json!({
        "group_email": "sa@example.com",
        "member_email": "bot@proj.iam.gserviceaccount.com",
        "removed": true
    }))
    .unwrap();
    assert!(member_item.error.is_empty());

    let gcp_item: GcpSaCleanupItem = serde_json::from_value(json!({
        "project_id": "p1",
        "sa_email": "bot@proj.iam.gserviceaccount.com",
        "exists_in_gcp": true,
        "deleted": false
    }))
    .unwrap();
    assert!(gcp_item.error.is_empty());

    // MediaActivityRecord & DashboardMediaResp
    let rec: MediaActivityRecord = serde_json::from_value(json!({
        "created_at": "2026-01-01T00:00:00Z",
        "task_id": "t1",
        "task_name": "Anime",
        "action": "added",
        "media_title": "Frieren",
        "episode_label": "S01E01 · 1080p",
        "file_name": "Frieren S01E01 1080p.mkv",
        "rel_path": "Frieren/Season 1/Frieren S01E01 1080p.mkv",
        "file_size": 1024,
        "meta_gc_count": 0
    }))
    .expect("minimal MediaActivityRecord must deserialize");
    assert_eq!(rec.id, 0);
    assert!(rec.poster_url.is_none());
    assert!(rec.emby_web_url.is_none());

    let dash = DashboardMediaResp::default();
    let dash_rt: DashboardMediaResp =
        serde_json::from_str(&serde_json::to_string(&dash).unwrap()).unwrap();
    assert!(!dash_rt.emby_connected);
    assert_eq!(dash_rt.today_added_count, 0);

    // Config helpers: mask_email, constant_time_eq, password hashing
    assert_eq!(mask_email("a@example.com"), "a***@example.com");
    assert_eq!(mask_email("ab@example.com"), "a***@example.com");
    assert_eq!(mask_email("abcde@example.com"), "a***e@example.com");
    assert_eq!(
        mask_email("alice.smith@example.com"),
        "ali***th@example.com"
    );
    assert_eq!(mask_email("@example.com"), "***@example.com");
    assert_eq!(mask_email("  no-at-sign  "), "no-at-sign");

    assert!(constant_time_eq(b"abc", b"abc"));
    assert!(!constant_time_eq(b"abc", b"abd"));
    assert!(!constant_time_eq(b"abc", b"ab"));

    let pwd = generate_random_password();
    assert_eq!(pwd.len(), 24);
    assert!(pwd.chars().all(|c| c.is_ascii_alphanumeric()));

    let hashed = hash_password("TestPass!2026");
    assert!(hashed.starts_with(PASSWORD_HASH_PREFIX));
    assert!(is_password_hashed(&hashed));
    assert!(verify_password("TestPass!2026", &hashed));
    assert!(!verify_password("WrongPass", &hashed));
    assert!(!verify_password("TestPass!2026", "pbkdf2_sha256$0$aa$bb"));
    assert!(verify_password("legacy-plain", "legacy-plain"));

    let auth = AuthConfig {
        enabled: true,
        username: "admin".into(),
        password: hashed,
        api_token: "tok-1".into(),
    };
    let auth_rt: AuthConfig = serde_json::from_str(&serde_json::to_string(&auth).unwrap()).unwrap();
    assert_eq!(auth_rt.api_token, "tok-1");
    assert!(verify_password("TestPass!2026", &auth_rt.password));
}

// ============================================================================
// 2. Media Parsing, File Extension Classification & Path Utilities
// ============================================================================

#[test]
fn media_title_and_episode_parsing_edge_cases() {
    // Empty and separator-only inputs
    for empty in ["", "/", "///", r"\", r"\\\"] {
        assert_eq!(
            parse_media_title_and_episode(empty),
            (String::new(), String::new(), String::new()),
            "expected empty tuple for {empty:?}"
        );
    }

    // Standard series with Season folder, trailing year, SxxExx, and 1080p
    assert_eq!(
        parse_media_title_and_episode(
            "BanG.Dream!.YUME∞MITA (2026)/Season 1/BanG.Dream!.YUME∞MITA S01E13 1080p.mkv"
        ),
        (
            "BanG.Dream!.YUME∞MITA".to_string(),
            "S01E13 · 1080p".to_string(),
            "BanG.Dream!.YUME∞MITA S01E13 1080p.mkv".to_string()
        )
    );

    // Skips Season, Specials, SP, OVA, S01, and 4-digit year folders
    assert_eq!(
        parse_media_title_and_episode(r"Anime\Steins Gate (2011)\SP\OVA\S01\1905\clip.4K.mkv"),
        (
            "Steins Gate".to_string(),
            "2160p".to_string(),
            "clip.4K.mkv".to_string()
        )
    );

    // Root-level file or all-skipped parents fall back to filename stem
    assert_eq!(
        parse_media_title_and_episode("2025/Season 1/Inception (2010).mkv"),
        (
            "Inception".to_string(),
            String::new(),
            "Inception (2010).mkv".to_string()
        )
    );

    // Non-year trailing parens are preserved; year-only title "(2021)" is preserved
    assert_eq!(
        parse_media_title_and_episode("Shows/The Office (US)/Season 3/s03e09.720p.mkv"),
        (
            "The Office (US)".to_string(),
            "S03E09 · 720p".to_string(),
            "s03e09.720p.mkv".to_string()
        )
    );
    assert_eq!(
        parse_media_title_and_episode("(2021)/ep.mkv"),
        ("(2021)".to_string(), String::new(), "ep.mkv".to_string())
    );

    // Multi-digit season & episode, CJK title, episode without quality
    assert_eq!(
        parse_media_title_and_episode("动漫/葬送的芙莉莲 (2023)/Season 1/葬送的芙莉莲 s10e100.mkv"),
        (
            "葬送的芙莉莲".to_string(),
            "S10E100".to_string(),
            "葬送的芙莉莲 s10e100.mkv".to_string()
        )
    );

    // Incomplete episode tokens (no episode digits or no season digits) produce no episode badge
    assert_eq!(
        parse_media_title_and_episode("Movies/Dune (2021)/Dune.S1E.SE01.BluRay.mkv"),
        (
            "Dune".to_string(),
            String::new(),
            "Dune.S1E.SE01.BluRay.mkv".to_string()
        )
    );

    // Quality precedence: 2160p/4K > 1080p > 720p
    assert_eq!(
        parse_media_title_and_episode("Movies/Test/Test.2160p.1080p.mkv").1,
        "2160p"
    );
    assert_eq!(
        parse_media_title_and_episode("Movies/Test/Test.1080p.720p.mkv").1,
        "1080p"
    );
}

#[test]
fn file_extension_classification_and_media_filtering_edge_cases() {
    let parsed = parse_ext_set(" .MKV ; mp4 ； .ASS , srt  .mkv  ");
    let expected: HashSet<String> = [".mkv", ".mp4", ".ass", ".srt"]
        .into_iter()
        .map(String::from)
        .collect();
    assert_eq!(parsed, expected);
    assert!(parse_ext_set("  ; ； , ").is_empty());

    assert_eq!(file_ext_lower("Movie.2160P.MKV"), ".mkv");
    assert_eq!(file_ext_lower("Show/Season 1/S01E01.zh-CN.ASS"), ".ass");
    assert_eq!(file_ext_lower("archive.tar.gz"), ".gz");
    assert_eq!(file_ext_lower("NO_EXTENSION"), "");
    assert_eq!(file_ext_lower(".gitignore"), "");
    assert_eq!(file_ext_lower(".hidden.NFO"), ".nfo");
    assert_eq!(file_ext_lower("trailing_dot."), ".");

    let kws = parse_keywords(" Sample ； 预告 ; @eaDir ; ");
    assert_eq!(kws, vec!["sample", "预告", "@eadir"]);
    assert!(is_excluded_by_keywords("Movies/SAMPLE_01.mkv", &kws));
    assert!(is_excluded_by_keywords("番剧/最新预告.mp4", &kws));
    assert!(!is_excluded_by_keywords("Movies/Dune.mkv", &kws));
    assert!(!is_excluded_by_keywords("Movies/SAMPLE_01.mkv", &[]));

    assert!(is_bdmv_or_dvd_fragment("Disc/BDMV/STREAM/00001.m2ts"));
    assert!(is_bdmv_or_dvd_fragment(r"Disc\bdmv\playlist\00000.mpls"));
    assert!(is_bdmv_or_dvd_fragment("BDMV/STREAM/00002.m2ts"));
    assert!(is_bdmv_or_dvd_fragment("DVD/VIDEO_TS/VTS_01_1.VOB"));
    assert!(!is_bdmv_or_dvd_fragment("Movies/BDMV_Doc/Movie.mkv"));
}

#[test]
fn path_utils_normalization_parent_descendant_and_safe_joins() {
    // norm_slash_path
    assert_eq!(norm_slash_path(""), "");
    assert_eq!(norm_slash_path("   "), "");
    assert_eq!(norm_slash_path("/"), "/");
    assert_eq!(norm_slash_path("///"), "/");
    assert_eq!(norm_slash_path(r"\\\"), "/");
    assert_eq!(norm_slash_path("  /Media/Anime///  "), "/Media/Anime");
    assert_eq!(
        norm_slash_path(r"\\NAS\Media\Season 1\"),
        "//NAS/Media/Season 1"
    );
    assert_eq!(norm_slash_path("relative/path/"), "relative/path");

    // parent_slash_path
    assert_eq!(parent_slash_path(""), "/");
    assert_eq!(parent_slash_path("/"), "/");
    assert_eq!(parent_slash_path("/Media"), "/");
    assert_eq!(parent_slash_path("/Media/"), "/");
    assert_eq!(parent_slash_path("/Media/Anime/S01"), "/Media/Anime");
    assert_eq!(parent_slash_path(r"\Media\Anime\S01\"), "/Media/Anime");
    assert_eq!(parent_slash_path("relative_leaf"), "");
    assert_eq!(parent_slash_path("relative/nested/leaf"), "relative/nested");

    // is_strict_descendant_path
    assert!(is_strict_descendant_path("/Media/Anime/Ep1.strm", "/Media"));
    assert!(is_strict_descendant_path(
        r"\Media\Anime\Ep1.strm",
        "/Media/"
    ));
    assert!(is_strict_descendant_path("/Media", "/"));
    assert!(!is_strict_descendant_path("/", "/"));
    assert!(!is_strict_descendant_path("/Media", "/Media"));
    assert!(!is_strict_descendant_path("/Media/", "/Media"));
    assert!(!is_strict_descendant_path("/Media2/Anime", "/Media"));
    assert!(!is_strict_descendant_path("", "/Media"));
    assert!(!is_strict_descendant_path("/Media/Anime", ""));

    // join_rel_path: valid joins and traversal/boundary rejections
    let tmp = tempfile::TempDir::new().expect("create tempdir");
    let base = tmp.path();

    let nested = join_rel_path(base, "动漫/Season 1/a..b (2026).nfo")
        .expect("valid Unicode and double-dot-in-filename should succeed");
    assert_eq!(
        nested,
        base.join("动漫").join("Season 1").join("a..b (2026).nfo")
    );

    let win_sep = join_rel_path(base, r"Movies\Dune\poster.jpg")
        .expect("backslash-separated relative path should succeed");
    assert_eq!(win_sep, base.join("Movies").join("Dune").join("poster.jpg"));

    for bad in [
        "",
        "/",
        "///",
        r"\",
        ".",
        "..",
        "./local.nfo",
        "../escape.nfo",
        r"..\escape.nfo",
        "a/b/../../../escape.nfo",
        "a/./b.nfo",
        "/etc/passwd",
        r"\Windows\System32\drivers\etc\hosts",
        "dir/evil\0name.nfo",
    ] {
        assert!(
            join_rel_path(base, bad).is_err(),
            "join_rel_path must reject {bad:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn path_utils_join_rel_path_blocks_symlink_escapes_and_permits_in_root_symlinks() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::TempDir::new().expect("create tempdir");
    let root = tmp.path().join("root");
    let outside = tmp.path().join("outside");
    let inside = root.join("inside_real");
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    symlink(&outside, root.join("escape_link")).unwrap();
    assert!(join_rel_path(&root, "escape_link/secret.nfo").is_err());

    symlink(outside.join("nonexistent"), root.join("dangling_link")).unwrap();
    assert!(join_rel_path(&root, "dangling_link/file.nfo").is_err());

    symlink(&inside, root.join("safe_alias")).unwrap();
    let ok =
        join_rel_path(&root, "safe_alias/poster.jpg").expect("in-root symlink should be permitted");
    assert_eq!(ok, root.join("safe_alias").join("poster.jpg"));
}

// ============================================================================
// 3. Drive Roles & Metadata Transfer Pipeline Tests
// ============================================================================

#[test]
fn drive_role_normalization_sa_fallback_ranking_and_labels() {
    // Canonical roles and aliases (case-insensitive, trimmed)
    let cases = [
        ("reader", Some("reader")),
        ("  READER  ", Some("reader")),
        ("viewer", Some("reader")),
        ("Viewer", Some("reader")),
        ("commenter", Some("commenter")),
        ("COMMENTER", Some("commenter")),
        ("writer", Some("writer")),
        ("contributor", Some("writer")),
        ("Contributor", Some("writer")),
        ("fileOrganizer", Some("fileOrganizer")),
        ("fileorganizer", Some("fileOrganizer")),
        ("content_manager", Some("fileOrganizer")),
        ("Content_Manager", Some("fileOrganizer")),
        ("organizer", Some("organizer")),
        ("manager", Some("organizer")),
        ("MANAGER", Some("organizer")),
        ("remove", Some("remove")),
        ("Remove", Some("remove")),
        ("owner", None),
        ("admin", None),
        ("", None),
        ("   ", None),
    ];
    for (input, expected) in cases {
        assert_eq!(
            normalize_drive_role_target(input),
            expected,
            "normalize_drive_role_target({input:?})"
        );
    }

    // SA role normalization falls back safely to "reader" for organizer/remove/unknown
    assert_eq!(normalize_sa_drive_role("content_manager"), "fileOrganizer");
    assert_eq!(normalize_sa_drive_role("fileOrganizer"), "fileOrganizer");
    assert_eq!(normalize_sa_drive_role("contributor"), "writer");
    assert_eq!(normalize_sa_drive_role("commenter"), "commenter");
    assert_eq!(normalize_sa_drive_role("viewer"), "reader");
    assert_eq!(normalize_sa_drive_role("organizer"), "reader");
    assert_eq!(normalize_sa_drive_role("manager"), "reader");
    assert_eq!(normalize_sa_drive_role("remove"), "reader");
    assert_eq!(normalize_sa_drive_role(""), "reader");
    assert_eq!(normalize_sa_drive_role("bogus"), "reader");

    // Monotonic privilege ranks and alias equivalence
    assert_eq!(drive_role_rank("organizer"), 5);
    assert_eq!(drive_role_rank("manager"), 5);
    assert_eq!(drive_role_rank("fileOrganizer"), 4);
    assert_eq!(drive_role_rank("content_manager"), 4);
    assert_eq!(drive_role_rank("writer"), 3);
    assert_eq!(drive_role_rank("contributor"), 3);
    assert_eq!(drive_role_rank("commenter"), 2);
    assert_eq!(drive_role_rank("reader"), 1);
    assert_eq!(drive_role_rank("viewer"), 1);
    assert_eq!(drive_role_rank("remove"), 0);
    assert_eq!(drive_role_rank("no_access"), 0);
    assert_eq!(drive_role_rank("unknown"), 0);
    assert!(drive_role_rank("organizer") > drive_role_rank("fileOrganizer"));
    assert!(drive_role_rank("fileOrganizer") > drive_role_rank("writer"));
    assert!(drive_role_rank("writer") > drive_role_rank("commenter"));
    assert!(drive_role_rank("commenter") > drive_role_rank("reader"));
    assert!(drive_role_rank("reader") > drive_role_rank("remove"));

    // Chinese UI labels
    assert_eq!(drive_role_cn_label("organizer"), "管理员 (manager)");
    assert_eq!(drive_role_cn_label("  MANAGER "), "管理员 (manager)");
    assert_eq!(
        drive_role_cn_label("fileOrganizer"),
        "内容管理员 (content_manager)"
    );
    assert_eq!(
        drive_role_cn_label("content_manager"),
        "内容管理员 (content_manager)"
    );
    assert_eq!(drive_role_cn_label("writer"), "贡献者 (contributor)");
    assert_eq!(drive_role_cn_label("contributor"), "贡献者 (contributor)");
    assert_eq!(drive_role_cn_label("commenter"), "评论者 (commenter)");
    assert_eq!(drive_role_cn_label("reader"), "查看者 (viewer)");
    assert_eq!(drive_role_cn_label("viewer"), "查看者 (viewer)");
    assert_eq!(drive_role_cn_label("no_access"), "无访问权限");
    assert_eq!(drive_role_cn_label("remove"), "无访问权限");
    assert_eq!(drive_role_cn_label("something_else"), "未知");
}

fn make_cloud_node(id: &str, name: &str, size: i64) -> CloudNode {
    CloudNode {
        id: id.to_string(),
        drive_id: "drv-test".to_string(),
        parent_id: "parent-1".to_string(),
        name: name.to_string(),
        mime_type: "application/xml".to_string(),
        is_dir: false,
        size,
        md5_checksum: String::new(),
        modified_time: Utc
            .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
            .unwrap()
            .timestamp(),
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

fn empty_read_pool() -> MetaReadPool {
    MetaReadPool {
        accounts: Arc::new(Vec::new()),
        pool_key: "pool-read-test".to_string(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 5,
    }
}

fn empty_write_pool() -> MetaWritePool {
    MetaWritePool {
        accounts: Arc::new(Vec::new()),
        pool_key: "pool-write-test".to_string(),
        strategy: PoolScheduleStrategy::Failover,
        cooldown_base_secs: 5,
    }
}

#[tokio::test]
async fn metadata_transfer_download_batch_empty_dedup_overwrite_and_resolver() {
    let tmp = tempfile::TempDir::new().expect("create tempdir");
    let db = Database::open(&tmp.path().join("transfer.db")).expect("open db");
    let hub = GoogleDriveHub::new("", 20.0).expect("create hub");
    let pipeline = MetadataTransferPipeline::new(hub, db);
    let read_pool = empty_read_pool();

    // 1) Empty batch short-circuits cleanly
    let empty_out = pipeline
        .download_batch(
            Vec::new(),
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv-test".into(),
                concurrency: 4,
                control: None,
                stream_to_path: false,
                local_mount_resolver: None,
                on_rate_limit_backoff: None,
                on_progress: None,
            },
        )
        .await;
    assert!(!empty_out.was_cancelled);
    assert_eq!(empty_out.downloaded, 0);
    assert!(empty_out.events.is_empty());
    assert!(empty_out.errors.is_empty());

    // 2) Local mount download with deduplication, overwrite action, and progress callback
    let mount_root = tmp.path().join("mount");
    let dst_root = tmp.path().join("dst");
    std::fs::create_dir_all(mount_root.join("Show")).unwrap();
    std::fs::write(mount_root.join("Show/poster.nfo"), b"<movie>v1</movie>").unwrap();
    std::fs::write(mount_root.join("Show/fanart.jpg"), b"JPEGDATA").unwrap();

    let dst_nfo = dst_root.join("Show/poster.nfo");
    let dst_jpg = dst_root.join("Show/fanart.jpg");

    let item_create = MetaDownloadItem {
        node: make_cloud_node("f1", "poster.nfo", 17),
        full_cp: "/Drive/Show/poster.nfo".into(),
        rel_path: "Show/poster.nfo".into(),
        dst: dst_nfo.clone(),
        dst_display: dst_nfo.to_string_lossy().to_string(),
        local_mount_root: mount_root.to_string_lossy().to_string(),
        use_local_mount: true,
        is_overwrite: false,
    };
    let item_dup = MetaDownloadItem {
        node: make_cloud_node("f1-dup", "poster.nfo", 17),
        ..item_create.clone()
    };
    let item_overwrite = MetaDownloadItem {
        node: make_cloud_node("f2", "fanart.jpg", 8),
        full_cp: "/Drive/Show/fanart.jpg".into(),
        rel_path: "Show/fanart.jpg".into(),
        dst: dst_jpg.clone(),
        dst_display: dst_jpg.to_string_lossy().to_string(),
        local_mount_root: mount_root.to_string_lossy().to_string(),
        use_local_mount: true,
        is_overwrite: true,
    };

    let progress = Arc::new(Mutex::new(Vec::<(usize, usize)>::new()));
    let progress_cb = Arc::clone(&progress);

    let out = pipeline
        .download_batch(
            vec![item_create, item_dup, item_overwrite],
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv-test".into(),
                concurrency: 2,
                control: None,
                stream_to_path: false,
                local_mount_resolver: None,
                on_rate_limit_backoff: None,
                on_progress: Some(Arc::new(move |done, total, _cap| {
                    progress_cb.lock().unwrap().push((done, total));
                })),
            },
        )
        .await;

    assert!(!out.was_cancelled);
    assert_eq!(out.downloaded, 2);
    assert!(out.errors.is_empty(), "unexpected errors: {:?}", out.errors);
    assert_eq!(out.events.len(), 3);
    assert_eq!(out.events[0].as_ref().unwrap().action, "create");
    assert!(out.events[1].is_none(), "duplicate dst slot should be None");
    assert_eq!(out.events[2].as_ref().unwrap().action, "update_meta");
    assert_eq!(
        std::fs::read_to_string(&dst_nfo).unwrap(),
        "<movie>v1</movie>"
    );
    assert_eq!(std::fs::read(&dst_jpg).unwrap(), b"JPEGDATA");

    let mut prog_entries = progress.lock().unwrap().clone();
    prog_entries.sort();
    assert_eq!(prog_entries, vec![(1, 2), (2, 2)]);

    // 3) Custom local_mount_resolver redirects source path and propagates resolver errors
    let alt_src = tmp.path().join("alt.nfo");
    std::fs::write(&alt_src, b"<alt/>").unwrap();
    let alt_src_clone = alt_src.clone();
    let dst_resolved = dst_root.join("Show/resolved.nfo");

    let resolved_item = MetaDownloadItem {
        node: make_cloud_node("f3", "resolved.nfo", 6),
        full_cp: "/Drive/Show/resolved.nfo".into(),
        rel_path: "Show/resolved.nfo".into(),
        dst: dst_resolved.clone(),
        dst_display: dst_resolved.to_string_lossy().to_string(),
        local_mount_root: mount_root.to_string_lossy().to_string(),
        use_local_mount: true,
        is_overwrite: false,
    };

    let resolved_out = pipeline
        .download_batch(
            vec![resolved_item],
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv-test".into(),
                concurrency: 1,
                control: None,
                stream_to_path: false,
                local_mount_resolver: Some(Arc::new(move |_raw| Ok(alt_src_clone.clone()))),
                on_rate_limit_backoff: None,
                on_progress: None,
            },
        )
        .await;
    assert_eq!(resolved_out.downloaded, 1);
    assert!(resolved_out.errors.is_empty());
    assert_eq!(std::fs::read_to_string(&dst_resolved).unwrap(), "<alt/>");
}

#[tokio::test]
async fn metadata_transfer_download_rejects_traversal_and_handles_cancellation() {
    let tmp = tempfile::TempDir::new().expect("create tempdir");
    let db = Database::open(&tmp.path().join("transfer_err.db")).expect("open db");
    let hub = GoogleDriveHub::new("", 20.0).expect("create hub");
    let pipeline = MetadataTransferPipeline::new(hub, db);
    let read_pool = empty_read_pool();

    let mount_root = tmp.path().join("mount");
    std::fs::create_dir_all(&mount_root).unwrap();
    let dst = tmp.path().join("dst/escape.nfo");

    // 1) Traversal rel_path is rejected by join_rel_path and reported in outcome.errors
    let bad_item = MetaDownloadItem {
        node: make_cloud_node("f-bad", "escape.nfo", 10),
        full_cp: "/Drive/../escape.nfo".into(),
        rel_path: "../escape.nfo".into(),
        dst: dst.clone(),
        dst_display: dst.to_string_lossy().to_string(),
        local_mount_root: mount_root.to_string_lossy().to_string(),
        use_local_mount: true,
        is_overwrite: false,
    };

    let bad_out = pipeline
        .download_batch(
            vec![bad_item],
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv-test".into(),
                concurrency: 1,
                control: None,
                stream_to_path: false,
                local_mount_resolver: None,
                on_rate_limit_backoff: None,
                on_progress: None,
            },
        )
        .await;
    assert!(!bad_out.was_cancelled);
    assert_eq!(bad_out.downloaded, 0);
    assert_eq!(bad_out.errors.len(), 1);
    assert_eq!(bad_out.errors[0].0, "../escape.nfo");
    assert!(!dst.exists());

    // 2) Pre-cancelled JobControl aborts before spawning work
    let ctrl = Arc::new(JobControl::new());
    ctrl.cancel();
    let cancel_item = MetaDownloadItem {
        node: make_cloud_node("f-cancel", "cancel.nfo", 10),
        full_cp: "/Drive/cancel.nfo".into(),
        rel_path: "cancel.nfo".into(),
        dst: dst.clone(),
        dst_display: dst.to_string_lossy().to_string(),
        local_mount_root: mount_root.to_string_lossy().to_string(),
        use_local_mount: true,
        is_overwrite: false,
    };
    let cancel_out = pipeline
        .download_batch(
            vec![cancel_item],
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv-test".into(),
                concurrency: 2,
                control: Some(ctrl),
                stream_to_path: false,
                local_mount_resolver: None,
                on_rate_limit_backoff: None,
                on_progress: None,
            },
        )
        .await;
    assert!(cancel_out.was_cancelled);
    assert_eq!(cancel_out.downloaded, 0);
    assert!(!dst.exists());
}

#[tokio::test]
async fn metadata_transfer_upload_batch_empty_cancel_missing_file_and_empty_pool() {
    let tmp = tempfile::TempDir::new().expect("create tempdir");
    let db = Database::open(&tmp.path().join("transfer_up.db")).expect("open db");
    let hub = GoogleDriveHub::new("", 20.0).expect("create hub");
    let pipeline = MetadataTransferPipeline::new(hub, db);
    let write_pool = empty_write_pool();

    // 1) Empty upload batch
    let empty_out = pipeline
        .upload_batch(
            Vec::new(),
            &write_pool,
            MetaUploadOptions {
                concurrency: 2,
                use_resumable: false,
                upsert_node_immediately: false,
                control: None,
            },
        )
        .await;
    assert!(!empty_out.was_cancelled);
    assert!(empty_out.uploaded_items.is_empty());
    assert!(empty_out.errors.is_empty());

    // 2) Pre-cancelled JobControl
    let ctrl = Arc::new(JobControl::new());
    ctrl.cancel();
    let cancel_out = pipeline
        .upload_batch(
            vec![MetaUploadItem {
                drive_id: "drv-test".into(),
                parent_id: "p1".into(),
                existing_file_id: None,
                file_name: "poster.nfo".into(),
                rel_path: "Show/poster.nfo".into(),
                src: tmp.path().join("missing.nfo"),
                preloaded_bytes: None,
            }],
            &write_pool,
            MetaUploadOptions {
                concurrency: 2,
                use_resumable: false,
                upsert_node_immediately: false,
                control: Some(ctrl),
            },
        )
        .await;
    assert!(cancel_out.was_cancelled);
    assert!(cancel_out.uploaded_items.is_empty());
    assert!(cancel_out.errors.is_empty());

    // 3) Missing source file records error cleanly without panicking
    let missing_out = pipeline
        .upload_batch(
            vec![MetaUploadItem {
                drive_id: "drv-test".into(),
                parent_id: "p1".into(),
                existing_file_id: None,
                file_name: "missing.nfo".into(),
                rel_path: "Show/missing.nfo".into(),
                src: tmp.path().join("does_not_exist.nfo"),
                preloaded_bytes: None,
            }],
            &write_pool,
            MetaUploadOptions {
                concurrency: 1,
                use_resumable: false,
                upsert_node_immediately: false,
                control: None,
            },
        )
        .await;
    assert!(!missing_out.was_cancelled);
    assert!(missing_out.uploaded_items.is_empty());
    assert_eq!(missing_out.errors.len(), 1);
    assert_eq!(missing_out.errors[0].0, "Show/missing.nfo");

    // 4) Existing source file with empty write pool surfaces pool error cleanly
    let existing = tmp.path().join("existing.nfo");
    std::fs::write(&existing, b"<nfo/>").unwrap();
    let pool_err_out = pipeline
        .upload_batch(
            vec![MetaUploadItem {
                drive_id: "drv-test".into(),
                parent_id: "p1".into(),
                existing_file_id: None,
                file_name: "existing.nfo".into(),
                rel_path: "Show/existing.nfo".into(),
                src: existing,
                preloaded_bytes: None,
            }],
            &write_pool,
            MetaUploadOptions {
                concurrency: 1,
                use_resumable: false,
                upsert_node_immediately: false,
                control: None,
            },
        )
        .await;
    assert!(!pool_err_out.was_cancelled);
    assert!(pool_err_out.uploaded_items.is_empty());
    assert_eq!(pool_err_out.errors.len(), 1);
    assert_eq!(pool_err_out.errors[0].0, "Show/existing.nfo");
}
