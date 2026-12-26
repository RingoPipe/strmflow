use super::super::template::UpstreamContext;
use super::control::{
    exec_condition, exec_delay, exec_merge, parse_delay_seconds, MAX_DELAY_SECONDS,
};
use super::execute_single_node;
use super::policy::{format_timeout_secs, is_cooperative_engine_node, resolve_node_timeout};
use super::triggers::exec_trigger;
use crate::db::Database;
use crate::engine::{JobControl, SyncCoordinator};
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::{WorkflowErrorPolicy, WorkflowNode};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

fn mk_node(id: &str, kind: &str, config: Value) -> WorkflowNode {
    WorkflowNode {
        id: id.into(),
        kind: kind.into(),
        label: id.into(),
        x: 0.0,
        y: 0.0,
        config,
        on_error: WorkflowErrorPolicy::Stop,
    }
}

#[test]
fn test_is_cooperative_engine_node_classification() {
    for kind in [
        "drive_pull_tree",
        "drive_incremental",
        "drive_dedupe",
        "task_sync",
        "test_coop_engine",
    ] {
        assert!(is_cooperative_engine_node(kind), "expected coop for {kind}");
    }
    for kind in [
        "delay",
        "condition",
        "merge",
        "media_migrate",
        "http_request",
        "rclone_refresh",
        "trigger_manual",
        "unknown_kind",
    ] {
        assert!(
            !is_cooperative_engine_node(kind),
            "unexpected coop for {kind}"
        );
    }
}

#[test]
fn test_resolve_node_timeout_explicit_caps_and_kind_defaults() {
    let explicit = mk_node("n1", "drive_pull_tree", json!({"timeout_secs": 45.5}));
    assert_eq!(
        resolve_node_timeout(&explicit),
        Some(Duration::from_secs_f64(45.5))
    );

    let capped = mk_node("n2", "delay", json!({"timeout_secs": 200_000.0}));
    assert_eq!(
        resolve_node_timeout(&capped),
        Some(Duration::from_secs(86_400))
    );

    // Non-positive or non-numeric timeout_secs falls back to kind default.
    let zero_timeout = mk_node("n3", "condition", json!({"timeout_secs": 0.0}));
    assert_eq!(
        resolve_node_timeout(&zero_timeout),
        Some(Duration::from_secs(30))
    );

    let neg_timeout = mk_node("n4", "http_request", json!({"timeout_secs": -5.0}));
    assert_eq!(
        resolve_node_timeout(&neg_timeout),
        Some(Duration::from_secs(120))
    );

    let str_timeout = mk_node("n5", "merge", json!({"timeout_secs": "10"}));
    assert_eq!(
        resolve_node_timeout(&str_timeout),
        Some(Duration::from_secs(30))
    );

    let delay = mk_node("n6", "delay", json!({"seconds": 12.5}));
    assert_eq!(
        resolve_node_timeout(&delay),
        Some(Duration::from_secs_f64(17.5))
    );

    for kind in [
        "drive_pull_tree",
        "drive_incremental",
        "drive_dedupe",
        "task_sync",
        "media_migrate",
        "test_coop_engine",
    ] {
        assert_eq!(resolve_node_timeout(&mk_node("e", kind, json!({}))), None);
    }

    let unknown = mk_node("n7", "custom_future_kind", json!({}));
    assert_eq!(
        resolve_node_timeout(&unknown),
        Some(Duration::from_secs(60))
    );
}

#[test]
fn test_format_timeout_secs_whole_and_fractional() {
    assert_eq!(format_timeout_secs(Duration::from_secs(30)), "30s");
    assert_eq!(format_timeout_secs(Duration::from_secs(0)), "0s");
    assert_eq!(format_timeout_secs(Duration::from_millis(150)), "0.15s");
    assert_eq!(format_timeout_secs(Duration::from_millis(1500)), "1.50s");
}

#[test]
fn test_parse_delay_seconds_defaults_and_clamping() {
    assert_eq!(parse_delay_seconds(&json!({})), 5.0);
    assert_eq!(parse_delay_seconds(&json!({"seconds": "bad"})), 5.0);
    assert_eq!(parse_delay_seconds(&json!({"seconds": -10.0})), 0.0);
    assert_eq!(parse_delay_seconds(&json!({"seconds": 0.0})), 0.0);
    assert_eq!(parse_delay_seconds(&json!({"seconds": 2.5})), 2.5);
    assert_eq!(
        parse_delay_seconds(&json!({"seconds": MAX_DELAY_SECONDS + 999.0})),
        MAX_DELAY_SECONDS
    );
}

#[test]
fn test_exec_condition_and_merge_passthrough_counters() {
    let ctx = UpstreamContext {
        ok: true,
        strm_created: 6,
        strm_deleted: 2,
        changed_count: 8,
        dedupe_found: 3,
        summaries: vec![],
        trigger_payload: json!({}),
    };

    let t_out = exec_condition(&json!({"rule": "always_true"}), &ctx).unwrap();
    assert_eq!(t_out.branch_taken.as_deref(), Some("true"));
    assert_eq!(t_out.strm_created, 6);
    assert_eq!(t_out.strm_deleted, 2);
    assert_eq!(t_out.changed_count, 8);
    assert_eq!(t_out.dedupe_found, 3);

    let f_out = exec_condition(&json!({"rule": "always_false"}), &ctx).unwrap();
    assert_eq!(f_out.branch_taken.as_deref(), Some("false"));

    let m_out = exec_merge(&ctx).unwrap();
    assert_eq!(m_out.branch_taken, None);
    assert_eq!(m_out.strm_created, 6);
    assert_eq!(m_out.strm_deleted, 2);
    assert_eq!(m_out.changed_count, 8);
    assert_eq!(m_out.dedupe_found, 3);
    assert_eq!(m_out.summary, "汇合完成：累计 +6 / -2 STRM，变更 8");
}

#[tokio::test]
async fn test_exec_delay_zero_and_pre_cancelled() {
    let ctx = UpstreamContext {
        ok: true,
        strm_created: 2,
        ..Default::default()
    };
    let ctrl = JobControl::new();
    let out = exec_delay(&json!({"seconds": 0}), &ctx, &ctrl)
        .await
        .unwrap();
    assert_eq!(out.summary, "已等待 0 秒");
    assert_eq!(out.strm_created, 2);

    let cancelled_ctrl = JobControl::new();
    cancelled_ctrl.cancel();
    let err = exec_delay(&json!({"seconds": 10}), &ctx, &cancelled_ctrl)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("工作流已取消"));

    let frac = exec_delay(&json!({"seconds": 0.01}), &ctx, &ctrl)
        .await
        .unwrap();
    assert_eq!(frac.summary, "已等待 0.01 秒");
    assert_eq!(frac.strm_created, 2);
}

#[test]
fn test_exec_trigger_all_kinds_and_fallbacks() {
    let cron = exec_trigger(&mk_node("t1", "trigger_cron", json!({"cron": "0 3 * * *"}))).unwrap();
    assert_eq!(cron.summary, "定时触发 (0 3 * * *)");

    let cron_empty = exec_trigger(&mk_node("t2", "trigger_cron", json!({}))).unwrap();
    assert_eq!(cron_empty.summary, "定时触发 (-)");

    let webhook = exec_trigger(&mk_node("t3", "trigger_webhook", json!({}))).unwrap();
    assert_eq!(webhook.summary, "外部 Webhook 接口触发");

    let event = exec_trigger(&mk_node(
        "t4",
        "trigger_event",
        json!({"event_type": "pool_degraded"}),
    ))
    .unwrap();
    assert_eq!(event.summary, "内部事件触发 (pool_degraded)");

    let event_empty = exec_trigger(&mk_node("t5", "trigger_event", json!({}))).unwrap();
    assert_eq!(event_empty.summary, "内部事件触发 (-)");

    let manual = exec_trigger(&mk_node("t6", "trigger_manual", json!({}))).unwrap();
    assert_eq!(manual.summary, "手动触发");
}

#[tokio::test]
async fn test_media_migrate_missing_rule_id_and_pre_cancelled_node() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("nodes_policy_test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let res = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        mk_node("mm1", "media_migrate", json!({"rule_id": "   "})),
        UpstreamContext::default(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(res.run.status, "failed");
    assert!(res
        .run
        .error
        .as_deref()
        .unwrap_or("")
        .contains("缺少必填字段 rule_id"));

    let ctrl = Arc::new(JobControl::new());
    ctrl.cancel();
    let cancelled = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        mk_node("d1", "delay", json!({"seconds": 0})),
        UpstreamContext::default(),
        ctrl,
    )
    .await;
    assert_eq!(cancelled.run.status, "cancelled");
    assert_eq!(cancelled.run.summary, "已取消执行");
    assert_eq!(cancelled.run.error.as_deref(), Some("工作流已取消"));

    coord.shutdown_log_writer().await;
}
