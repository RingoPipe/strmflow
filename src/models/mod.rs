pub mod config;
pub mod google;
pub mod integrations;
pub mod media;
pub mod mp_template;
pub mod sa;
pub mod sync;
pub mod workflow;

pub use config::*;
pub use google::*;
pub use integrations::*;
pub use media::*;
pub use mp_template::*;
pub use sa::*;
pub use sync::*;
pub use workflow::*;

pub(super) fn default_true() -> bool {
    true
}

pub(super) fn default_strm_exts() -> String {
    ".mkv;.mp4;.avi;.ts;.m2ts;.iso;.mov;.wmv;.flv;.rmvb;.webm;.mpg;.mpeg".to_string()
}

pub(super) fn default_meta_exts() -> String {
    ".nfo;.jpg;.jpeg;.png;.webp;.tbn;.svg;.ass;.srt;.ssa;.sup".to_string()
}

pub(super) fn default_upload_whitelist() -> String {
    ".nfo;.jpg;.jpeg;.png;.svg;.ass;.srt;.sup".to_string()
}

pub fn default_max_meta_size_mb() -> u64 {
    100
}

pub(in crate::models) fn redacted_secret_str(value: &str) -> &'static str {
    if value.trim().is_empty() {
        ""
    } else {
        "[REDACTED]"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_app_config_empty_json_defaults() {
        let cfg: AppConfig = serde_json::from_str("{}").expect("empty JSON should deserialize");
        assert!(cfg.auth.enabled);
        assert_eq!(cfg.auth.username, "admin");
        assert_eq!(cfg.server.gd_webhook_path, "/gd-webhook");
        assert_eq!(cfg.server.debounce_seconds, 5);
        assert_eq!(cfg.server.rclone_wait_seconds, 5);
        assert_eq!(cfg.server.fallback_poll_minutes, 15);
        assert_eq!(cfg.google.qps_limit, 4.0);
        assert_eq!(cfg.google.list_delay_ms, 250);
        assert_eq!(cfg.oauth_draft.scope_mode, "readonly");
        assert_eq!(cfg.logging.log_level, "info");
        assert!(cfg.telegram.use_google_proxy);
        assert!(cfg.telegram.notify_realtime_strm);
        assert!(cfg.telegram.notify_system_health);
        assert_eq!(cfg.wechat.mode, "app");
        assert_eq!(cfg.wechat.touser, "@all");
        assert!(cfg.wechat.notify_sync_task);
        assert!(cfg.wechat.notify_system_health);
        assert_eq!(cfg.custom_notify.method, "POST");
        assert!(cfg.custom_notify.notify_realtime_strm);
        assert!(cfg.custom_notify.notify_sync_task);
        assert!(cfg.custom_notify.notify_circuit_breaker);
        assert!(cfg.custom_notify.notify_emby_event);
        assert!(cfg.custom_notify.notify_system_health);
        assert_eq!(cfg.health_monitor.mount_probe_interval_secs, 300);
        assert_eq!(cfg.health_monitor.alert_cooldown_secs, 900);
        assert!((cfg.health_monitor.pool_healthy_ratio_threshold - 0.5).abs() < f64::EPSILON);
        assert_eq!(cfg.health_monitor.watch_expiry_warn_hours, 12);
        assert_eq!(cfg.strm_defaults.default_strm_mode, StrmMode::Cloud);
        assert_eq!(
            cfg.strm_defaults.default_cloud_link_type,
            CloudLinkType::Cd2
        );
        assert_eq!(cfg.strm_defaults.default_strm_exts, default_strm_exts());
        assert_eq!(cfg.strm_defaults.default_meta_exts, default_meta_exts());
        assert_eq!(
            cfg.strm_defaults.default_max_meta_size_mb,
            default_max_meta_size_mb()
        );
        assert!(cfg.strm_defaults.default_oversized_meta_approval_enabled);
        assert!(cfg.strm_defaults.default_circuit_breaker_enabled);
        assert_eq!(
            cfg.strm_defaults.default_upload_whitelist,
            default_upload_whitelist()
        );
        assert_eq!(cfg.strm_defaults.default_min_video_size_mb, 10);
    }

    #[test]
    fn test_google_auth_type_aliases() {
        for raw in ["\"oauth\"", "\"o_auth\"", "\"oauth2\""] {
            let parsed: GoogleAuthType =
                serde_json::from_str(raw).expect("OAuth alias should deserialize");
            assert_eq!(parsed, GoogleAuthType::OAuth);
        }
        let sa: GoogleAuthType = serde_json::from_str("\"service_account\"")
            .expect("service_account should deserialize");
        assert_eq!(sa, GoogleAuthType::ServiceAccount);
        assert_eq!(
            serde_json::to_string(&GoogleAuthType::OAuth).unwrap(),
            "\"oauth\""
        );
        assert_eq!(
            serde_json::to_string(&GoogleAuthType::ServiceAccount).unwrap(),
            "\"service_account\""
        );
    }

    #[test]
    fn test_google_account_partial_json_defaults() {
        let raw = r#"{
            "id": "acc-1",
            "name": "Primary",
            "email": "user@example.com",
            "created_at": "2026-01-01T00:00:00Z"
        }"#;
        let acc: GoogleAccount =
            serde_json::from_str(raw).expect("partial GoogleAccount should deserialize");
        assert_eq!(acc.auth_type, GoogleAuthType::OAuth);
        assert!(!acc.is_service_account());
        assert!(acc.enabled);
        assert!(acc.read_only_lock);
        assert_eq!(
            acc.effective_token_uri(),
            "https://oauth2.googleapis.com/token"
        );
    }

    #[test]
    fn test_drive_record_partial_json_defaults() {
        let raw = r#"{
            "drive_id": "drv-1",
            "account_id": "acc-1",
            "drive_name": "Media",
            "is_team_drive": true,
            "start_page_token": "100",
            "watch_channel_id": "",
            "watch_resource_id": "",
            "watch_expiration": null,
            "total_nodes": 42,
            "last_full_sync_at": null,
            "last_inc_sync_at": null
        }"#;
        let drv: DriveRecord =
            serde_json::from_str(raw).expect("partial DriveRecord should deserialize");
        assert_eq!(drv.pull_concurrency_mode, "auto");
        assert_eq!(drv.pull_concurrency, 0);
        assert_eq!(drv.pull_stream_cap, 0);
        assert!(drv.watch_account_id.is_empty());
        assert_eq!(drv.effective_watch_account_id(), "acc-1");
    }

    #[test]
    fn test_sync_task_partial_json_defaults() {
        let raw = r#"{
            "id": "task-1",
            "name": "Movies",
            "drive_id": "drv-1",
            "cloud_monitor_path": "/Movies",
            "cloud_monitor_folder_id": "fld-1",
            "strm_output_dir": "/strm/movies",
            "strm_mode": "cloud",
            "cloud_link_type": "cd2",
            "meta_download_source": "drive_api",
            "conflict_policy": "cloud_overwrite",
            "local_only_policy": "keep_local",
            "last_run_at": null,
            "last_status": "idle"
        }"#;
        let task: SyncTask =
            serde_json::from_str(raw).expect("partial SyncTask should deserialize");
        assert!(task.enabled);
        assert_eq!(task.num_threads, 0);
        assert_eq!(task.strm_exts, default_strm_exts());
        assert_eq!(task.meta_exts, default_meta_exts());
        assert_eq!(task.upload_meta_whitelist, default_upload_whitelist());
        assert!(task.skip_bdmv_fragments);
        assert!(task.download_missing_meta);
        assert!(task.enable_paired_orphan_gc);
        assert!(task.clean_empty_folders);
        assert!(task.direct_folder_delete_fastpath);
        assert!(task.circuit_breaker_enabled);
        assert_eq!(task.max_meta_size_mb, default_max_meta_size_mb());
        assert!(task.oversized_meta_approval_enabled);
        assert_eq!(task.max_delete_count, 200);
        assert!((task.max_delete_ratio - 0.15).abs() < f64::EPSILON);
    }

    #[test]
    fn test_sync_task_legacy_empty_defaults_and_rejects_unknown_enums() {
        let task: SyncTask =
            serde_json::from_str("{}").expect("empty SyncTask JSON should deserialize");
        assert!(task.enabled);
        assert_eq!(task.strm_mode, StrmMode::Cloud);
        assert_eq!(task.cloud_link_type, CloudLinkType::Cd2);
        assert_eq!(task.meta_download_source, MetaDownloadSource::DriveApi);
        assert_eq!(task.conflict_policy, MetaConflictPolicy::KeepLocal);
        assert_eq!(task.local_only_policy, MetaLocalOnlyPolicy::KeepLocal);
        assert_eq!(task.max_delete_count, 200);
        assert!((task.max_delete_ratio - 0.15).abs() < f64::EPSILON);

        for bad_payload in [
            r#"{"strm_mode":"future_mode"}"#,
            r#"{"cloud_link_type":"future_link"}"#,
            r#"{"meta_download_source":"future_source"}"#,
            r#"{"conflict_policy":"future_conflict"}"#,
            r#"{"local_only_policy":"future_local_policy"}"#,
        ] {
            assert!(
                serde_json::from_str::<SyncTask>(bad_payload).is_err(),
                "unknown enum variant in {bad_payload} must be rejected instead of coerced"
            );
        }

        assert!(
            serde_json::from_str::<PendingApprovalBatch>(r#"{"kind":"unknown_kind"}"#).is_err(),
            "unknown ApprovalBatchKind variant must be rejected instead of coerced"
        );
    }

    #[test]
    fn test_sync_execution_stats_and_pending_approval_partial_json_defaults() {
        let stats: SyncExecutionStats = serde_json::from_str(r#"{"task_id":"t1"}"#)
            .expect("partial SyncExecutionStats should deserialize");
        assert_eq!(stats.task_id, "t1");
        assert!(stats.task_name.is_empty());
        assert!(!stats.dry_run);
        assert_eq!(stats.strm_created, 0);
        assert!(stats.sample_actions.is_empty());
        assert!(stats.errors.is_empty());

        let batch: PendingApprovalBatch =
            serde_json::from_str(r#"{"id":"appr-legacy","task_id":"t1"}"#)
                .expect("partial PendingApprovalBatch should deserialize");
        assert_eq!(batch.id, "appr-legacy");
        assert_eq!(batch.task_id, "t1");
        assert!(batch.task_name.is_empty());
        assert!(batch.reason.is_empty());
        assert!(batch.delete_strm_paths.is_empty());
        assert!(batch.delete_folder_paths.is_empty());
    }

    #[test]
    fn test_drive_dedupe_options_partial_json_defaults() {
        let opts: DriveDedupeOptions =
            serde_json::from_str("{}").expect("empty DriveDedupeOptions should deserialize");
        assert!(opts.dry_run);
        assert!(opts.merge_duplicate_dirs);
        assert!(opts.dedupe_identical_files);
        assert_eq!(opts.size_mismatch_policy, SizeMismatchPolicy::KeepLargest);
        assert!(opts.clean_zero_byte_files);
        assert!(opts.clean_empty_dirs);
        assert_eq!(opts.concurrency, 0);
        assert!(!opts.allow_over_cap);
    }

    #[test]
    fn test_active_job_partial_json_defaults() {
        let raw = r#"{
            "id": "job-1",
            "kind": "task_sync",
            "target_id": "task-1",
            "target_name": "Movies",
            "action_label": "Sync",
            "phase": "scanning",
            "processed": 10,
            "total": 100,
            "started_at": "2026-01-01T00:00:00Z"
        }"#;
        let job: ActiveJob =
            serde_json::from_str(raw).expect("partial ActiveJob should deserialize");
        assert_eq!(job.state, "running");
        assert_eq!(job.elapsed_seconds, 0);
        assert!(!job.can_pause);
        assert!(!job.can_cancel);
    }

    #[test]
    fn test_workflow_definition_and_edge_partial_json_defaults() {
        let wf: WorkflowDefinition =
            serde_json::from_str("{}").expect("empty WorkflowDefinition should deserialize");
        assert!(wf.enabled);
        assert!(wf.nodes.is_empty());
        assert!(wf.edges.is_empty());
        assert!(wf.last_run_at.is_none());

        let edge: WorkflowEdge = serde_json::from_str(r#"{"id":"e1","source":"n1","target":"n2"}"#)
            .expect("partial WorkflowEdge should deserialize");
        assert_eq!(edge.source_port, "out");
    }

    #[test]
    fn test_sa_cleanup_req_partial_json_defaults() {
        let req: SaCleanupReq =
            serde_json::from_str("{}").expect("empty SaCleanupReq should deserialize");
        assert!(req.dry_run);
        assert!(!req.revoke_drive_permissions);
        assert!(!req.remove_from_org_group);
        assert!(!req.delete_org_group);
        assert!(!req.delete_gcp_sas);
        assert!(!req.delete_local_sas);
        assert!(!req.delete_pool);
    }
}
