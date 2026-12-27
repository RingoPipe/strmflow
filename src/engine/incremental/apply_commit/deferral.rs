use crate::engine::helpers::count_retryable_apply_errors;
use crate::engine::incremental::{IncrementalRunCtx, StagedIncrementalWindow, TaskApplyAggregate};
use crate::engine::{SyncCoordinator, MAX_CONSECUTIVE_TOKEN_DEFERRALS};
use crate::models::SyncExecutionStats;

pub(super) struct DeferralDecision {
    pub(super) force_advance_on_cap: bool,
    pub(super) prev_deferrals: usize,
    pub(super) retryable_apply_errors: usize,
    pub(super) suppress_deferred_retry_side_effects: bool,
}

pub(super) fn strip_unpersisted_deferred_approvals(agg: &mut TaskApplyAggregate) {
    // Pending approval batches are discarded when deferring cursor advance; strip
    // unpersisted approval IDs and alert broadcasts so history and notifications stay
    // consistent with SQLite `pending_approvals`.
    for rep in &mut agg.all_reports {
        rep.pending_approval_id = None;
    }
    for (_, rep) in &mut agg.task_updates {
        rep.pending_approval_id = None;
    }
    for pd in &mut agg.pending_downstream {
        pd.extra_broadcasts.clear();
        pd.stats.pending_approval_id = None;
    }
    agg.pending_downstream
        .retain(|pd| !pd.downstream_events.is_empty());
}

pub(super) fn log_and_record_deferral_outcome(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    window: &StagedIncrementalWindow,
    force_advance_on_cap: bool,
    prev_deferrals: usize,
    retryable_apply_errors: usize,
) {
    if force_advance_on_cap {
        coord.clear_token_deferral(ctx.drive_id);
        coord.emit_log(
            "ERROR",
            ctx.trigger_source,
            format!(
                "网盘 '{}' 在游标 {} 已连续暂缓 {} 次仍存在 {} 项错误或未解析孤儿节点，达到暂缓上限，本次强制提交目录树变更并推进游标至 {} 以防永久阻塞（请排查失败文件并按需执行全量对账）",
                window.drive.drive_name,
                window.base_token,
                prev_deferrals,
                retryable_apply_errors,
                window.new_token
            ),
        );
    } else if window.defer_token_advance {
        let deferral_count = coord.record_token_deferral(ctx.drive_id, &window.base_token);
        let repeat_note = if deferral_count >= 2 {
            format!(
                "（同一游标 {} 已连续暂缓 {} 次，上限 {} 次）",
                window.base_token, deferral_count, MAX_CONSECUTIVE_TOKEN_DEFERRALS
            )
        } else {
            String::new()
        };
        coord.emit_log(
            "WARN",
            ctx.trigger_source,
            format!(
                "网盘 '{}' 本轮增量同步存在 {} 项可重试错误或未解析孤儿节点，已暂缓推进游标与提交目录树变更，保持在 {} 等待下轮重试{}",
                window.drive.drive_name,
                retryable_apply_errors,
                window.base_token,
                repeat_note
            ),
        );
    } else {
        coord.clear_token_deferral(ctx.drive_id);
    }
}

pub(super) fn evaluate_post_apply_deferral(
    dry_run: bool,
    window: &mut StagedIncrementalWindow,
    pre_commit_retryable_errors: usize,
    prev_deferrals: usize,
    mut force_advance_on_cap: bool,
    reports: &[SyncExecutionStats],
) -> DeferralDecision {
    let post_apply_retryable_errors: usize = reports.iter().fold(0usize, |acc, r| {
        acc.saturating_add(count_retryable_apply_errors(r))
    });
    let new_post_apply_retryable_errors =
        post_apply_retryable_errors.saturating_sub(pre_commit_retryable_errors);
    if !dry_run && new_post_apply_retryable_errors > 0 && !force_advance_on_cap {
        if prev_deferrals >= MAX_CONSECUTIVE_TOKEN_DEFERRALS {
            force_advance_on_cap = true;
            window.defer_token_advance = false;
        } else {
            window.defer_token_advance = true;
        }
    }
    let suppress_deferred_retry_side_effects =
        !dry_run && window.defer_token_advance && prev_deferrals >= 1;
    DeferralDecision {
        force_advance_on_cap,
        prev_deferrals,
        retryable_apply_errors: post_apply_retryable_errors,
        suppress_deferred_retry_side_effects,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::incremental::{PendingBroadcast, PendingTaskDownstream};
    use crate::engine::overlay::StagedTreeOverlay;
    use crate::models::{
        AppConfig, DownstreamChangeEvent, DriveRecord, GoogleAccount, GoogleAuthType, SyncTask,
    };

    fn dummy_window(defer_token_advance: bool) -> StagedIncrementalWindow {
        let acc = GoogleAccount {
            id: "acc-1".to_string(),
            name: "Acc".to_string(),
            email: "a@example.com".to_string(),
            auth_type: GoogleAuthType::OAuth,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: chrono::Utc::now(),
        };
        let drive = DriveRecord {
            drive_id: "d1".to_string(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".to_string(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Movies".to_string(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok-1".to_string(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        };
        StagedIncrementalWindow {
            drive,
            acc,
            base_token: "tok-1".to_string(),
            new_token: "tok-2".to_string(),
            overlay: StagedTreeOverlay::default(),
            resolved_changes: Vec::new(),
            defer_token_advance,
            rclone_hints: Vec::new(),
            alist_refresh_paths: Vec::new(),
            deferred_rclone_alist: false,
        }
    }

    #[test]
    fn strip_unpersisted_deferred_approvals_clears_ids_broadcasts_and_empty_downstream() {
        let stats_with_event = SyncExecutionStats {
            pending_approval_id: Some("ap-1".to_string()),
            ..Default::default()
        };
        let stats_empty = SyncExecutionStats {
            pending_approval_id: Some("ap-2".to_string()),
            ..Default::default()
        };
        let alert = PendingBroadcast {
            event_kind: "approval".to_string(),
            title: "t".to_string(),
            body: "b".to_string(),
        };
        let mut agg = TaskApplyAggregate {
            all_reports: vec![stats_with_event.clone(), stats_empty.clone()],
            pending_downstream: vec![
                PendingTaskDownstream {
                    cfg: AppConfig::default(),
                    task_name: "t1".to_string(),
                    drive_id: "d1".to_string(),
                    protected_roots: Vec::new(),
                    downstream_events: vec![DownstreamChangeEvent {
                        action: "create".to_string(),
                        media_kind: "strm".to_string(),
                        is_dir: false,
                        cloud_rel_path: "a.mkv".to_string(),
                        local_path: "/strm/a.strm".to_string(),
                        file_size: 10,
                    }],
                    broadcast_event: String::new(),
                    broadcast_title: String::new(),
                    stats: stats_with_event.clone(),
                    extra_broadcasts: vec![alert.clone()],
                },
                PendingTaskDownstream {
                    cfg: AppConfig::default(),
                    task_name: "t2".to_string(),
                    drive_id: "d1".to_string(),
                    protected_roots: Vec::new(),
                    downstream_events: Vec::new(),
                    broadcast_event: String::new(),
                    broadcast_title: String::new(),
                    stats: stats_empty.clone(),
                    extra_broadcasts: vec![alert],
                },
            ],
            task_updates: vec![
                (SyncTask::default(), stats_with_event),
                (SyncTask::default(), stats_empty),
            ],
            delete_events: Vec::new(),
            approval_telemetry: Vec::new(),
        };

        strip_unpersisted_deferred_approvals(&mut agg);

        assert!(agg
            .all_reports
            .iter()
            .all(|r| r.pending_approval_id.is_none()));
        assert!(agg
            .task_updates
            .iter()
            .all(|(_, r)| r.pending_approval_id.is_none()));
        assert_eq!(agg.pending_downstream.len(), 1);
        assert!(agg.pending_downstream[0].extra_broadcasts.is_empty());
        assert!(agg.pending_downstream[0]
            .stats
            .pending_approval_id
            .is_none());
    }

    #[test]
    fn evaluate_post_apply_deferral_handles_dry_run_defer_cap_and_suppression() {
        let retryable_report = SyncExecutionStats {
            errors: vec!["写入 .strm 失败: disk busy".to_string()],
            ..Default::default()
        };

        // Dry run never defers or suppresses side effects.
        let mut dry_win = dummy_window(false);
        let dry_dec = evaluate_post_apply_deferral(
            true,
            &mut dry_win,
            0,
            2,
            false,
            std::slice::from_ref(&retryable_report),
        );
        assert!(!dry_win.defer_token_advance);
        assert!(!dry_dec.force_advance_on_cap);
        assert!(!dry_dec.suppress_deferred_retry_side_effects);

        // First live retryable error defers cursor without suppressing initial side effects.
        let mut first_win = dummy_window(false);
        let first_dec = evaluate_post_apply_deferral(
            false,
            &mut first_win,
            0,
            0,
            false,
            std::slice::from_ref(&retryable_report),
        );
        assert!(first_win.defer_token_advance);
        assert!(!first_dec.force_advance_on_cap);
        assert!(!first_dec.suppress_deferred_retry_side_effects);

        // Repeat deferral suppresses duplicate side effects.
        let mut repeat_win = dummy_window(false);
        let repeat_dec = evaluate_post_apply_deferral(
            false,
            &mut repeat_win,
            0,
            1,
            false,
            std::slice::from_ref(&retryable_report),
        );
        assert!(repeat_win.defer_token_advance);
        assert!(!repeat_dec.force_advance_on_cap);
        assert!(repeat_dec.suppress_deferred_retry_side_effects);

        // Reaching MAX_CONSECUTIVE_TOKEN_DEFERRALS forces advance and clears defer_token_advance.
        let mut cap_win = dummy_window(false);
        let cap_dec = evaluate_post_apply_deferral(
            false,
            &mut cap_win,
            0,
            MAX_CONSECUTIVE_TOKEN_DEFERRALS,
            false,
            &[retryable_report],
        );
        assert!(!cap_win.defer_token_advance);
        assert!(cap_dec.force_advance_on_cap);
        assert!(!cap_dec.suppress_deferred_retry_side_effects);
    }
}
