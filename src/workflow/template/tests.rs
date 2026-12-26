use super::*;
use serde_json::json;

#[test]
fn test_render_template_placeholders_and_defaults() {
    let empty_ctx = UpstreamContext {
        ok: true,
        ..Default::default()
    };
    let rendered_empty = render_template(
        "wf={{workflow_name}}|src={{trigger_source}}|sum={{summary}}|c={{strm_created}}|d={{strm_deleted}}|ch={{changed_count}}|dup={{dedupe_found}}|pl={{payload}}",
        "Nightly",
        "CronSchedule",
        &empty_ctx,
    );
    assert_eq!(
        rendered_empty,
        "wf=Nightly|src=CronSchedule|sum=上游已完成|c=0|d=0|ch=0|dup=0|pl="
    );

    let full_ctx = UpstreamContext {
        ok: true,
        strm_created: 12,
        strm_deleted: 3,
        changed_count: 19,
        dedupe_found: 4,
        summaries: vec!["Step1: ok".into(), "Step2: done".into()],
        trigger_payload: json!({"library": "movies"}),
    };
    let rendered_full = render_template(
        "{{workflow_name}}|{{trigger_source}}|{{summary}}|{{strm_created}}/{{strm_deleted}}/{{changed_count}}/{{dedupe_found}}|{{payload}}",
        "SyncAll",
        "Webhook",
        &full_ctx,
    );
    assert_eq!(
        rendered_full,
        "SyncAll|Webhook|Step1: ok；Step2: done|12/3/19/4|{\"library\":\"movies\"}"
    );
}

#[test]
fn test_eval_condition_all_rules_and_unknown() {
    let base_ctx = UpstreamContext {
        ok: true,
        strm_created: 5,
        strm_deleted: 0,
        changed_count: 5,
        dedupe_found: 2,
        summaries: vec![],
        trigger_payload: json!({"tag": "4K_Anime"}),
    };
    let empty_ctx = UpstreamContext {
        ok: false,
        ..Default::default()
    };

    let (hit, desc) = eval_condition(&json!({}), &base_ctx);
    assert!(hit);
    assert!(desc.contains("True"));
    assert!(!eval_condition(&json!({"rule": "prev_has_changes"}), &empty_ctx).0);

    assert!(
        eval_condition(
            &json!({"rule": "prev_strm_created_gte", "threshold": 5}),
            &base_ctx
        )
        .0
    );
    assert!(
        !eval_condition(
            &json!({"rule": "prev_strm_created_gte", "threshold": 6}),
            &base_ctx
        )
        .0
    );

    assert!(eval_condition(&json!({"rule": "prev_errors_empty"}), &base_ctx).0);
    assert!(!eval_condition(&json!({"rule": "prev_errors_empty"}), &empty_ctx).0);

    assert!(
        eval_condition(
            &json!({"rule": "prev_dedupe_found", "threshold": 0}),
            &base_ctx
        )
        .0
    );
    assert!(
        eval_condition(
            &json!({"rule": "prev_dedupe_found", "threshold": 2}),
            &base_ctx
        )
        .0
    );
    assert!(
        !eval_condition(
            &json!({"rule": "prev_dedupe_found", "threshold": 3}),
            &base_ctx
        )
        .0
    );

    assert!(
        eval_condition(
            &json!({"rule": "payload_contains", "keyword": "anime"}),
            &base_ctx
        )
        .0
    );
    assert!(
        !eval_condition(
            &json!({"rule": "payload_contains", "keyword": "missing"}),
            &base_ctx
        )
        .0
    );
    assert!(
        !eval_condition(
            &json!({"rule": "payload_contains", "keyword": "   "}),
            &base_ctx
        )
        .0
    );

    assert!(eval_condition(&json!({"rule": "always_true"}), &empty_ctx).0);
    assert!(!eval_condition(&json!({"rule": "always_false"}), &base_ctx).0);

    let (hit, desc) = eval_condition(&json!({"rule": "custom_unknown"}), &base_ctx);
    assert!(!hit);
    assert_eq!(desc, "未知条件规则 'custom_unknown'");
}

#[test]
fn test_eval_condition_and_render_boundary_cases() {
    let deleted_only = UpstreamContext {
        ok: true,
        strm_deleted: 2,
        ..Default::default()
    };
    assert!(eval_condition(&json!({"rule": "prev_has_changes"}), &deleted_only).0);

    let changed_only = UpstreamContext {
        ok: true,
        changed_count: 1,
        ..Default::default()
    };
    assert!(eval_condition(&json!({"rule": "prev_has_changes"}), &changed_only).0);

    let zero_ctx = UpstreamContext {
        ok: true,
        ..Default::default()
    };
    assert!(
        eval_condition(
            &json!({"rule": "prev_strm_created_gte", "threshold": 0}),
            &zero_ctx
        )
        .0
    );
    assert!(!eval_condition(&json!({"rule": "prev_strm_created_gte"}), &zero_ctx).0);

    // prev_dedupe_found clamps threshold=0 up to 1 so zero findings never triggers true.
    assert!(
        !eval_condition(
            &json!({"rule": "prev_dedupe_found", "threshold": 0}),
            &zero_ctx
        )
        .0
    );

    let trimmed_kw_ctx = UpstreamContext {
        ok: true,
        trigger_payload: json!({"source": "Anime_4K"}),
        ..Default::default()
    };
    assert!(
        eval_condition(
            &json!({"rule": "payload_contains", "keyword": "  anime_4k  "}),
            &trimmed_kw_ctx
        )
        .0
    );

    let rendered = render_template(
        "{{workflow_name}}-{{workflow_name}}|{{unknown_placeholder}}",
        "Alpha",
        "Manual",
        &zero_ctx,
    );
    assert_eq!(rendered, "Alpha-Alpha|{{unknown_placeholder}}");
}

#[test]
fn test_upstream_context_aggregate_and_is_trigger_kind() {
    use super::context::is_trigger_kind;
    use crate::models::{WorkflowEdge, WorkflowNodeRun};
    use crate::workflow::nodes::NodeExecResult;
    use std::collections::HashMap;

    for kind in [
        "trigger_manual",
        "trigger_cron",
        "trigger_webhook",
        "trigger_event",
    ] {
        assert!(is_trigger_kind(kind));
    }
    for kind in ["delay", "condition", "merge", "task_sync", ""] {
        assert!(!is_trigger_kind(kind));
    }

    let payload = json!({"k": "v"});
    let empty_agg = UpstreamContext::aggregate(&[], &HashMap::new(), &payload);
    assert!(empty_agg.ok);
    assert_eq!(empty_agg.strm_created, 0);
    assert_eq!(empty_agg.trigger_payload, payload);
    assert!(empty_agg.summaries.is_empty());

    let e_trig = WorkflowEdge {
        id: "e0".into(),
        source: "trig".into(),
        source_port: "out".into(),
        target: "m".into(),
    };
    let e_ok = WorkflowEdge {
        id: "e1".into(),
        source: "s1".into(),
        source_port: "out".into(),
        target: "m".into(),
    };
    let e_fail = WorkflowEdge {
        id: "e2".into(),
        source: "s2".into(),
        source_port: "out".into(),
        target: "m".into(),
    };
    let e_missing = WorkflowEdge {
        id: "e3".into(),
        source: "ghost".into(),
        source_port: "out".into(),
        target: "m".into(),
    };

    let mut results = HashMap::new();
    results.insert(
        "trig".to_string(),
        NodeExecResult {
            run: WorkflowNodeRun {
                node_id: "trig".into(),
                label: "Manual".into(),
                kind: "trigger_manual".into(),
                status: "success".into(),
                duration_ms: 1,
                summary: "trigger summary excluded".into(),
                error: None,
                branch_taken: None,
                strm_created: 0,
                strm_deleted: 0,
                changed_count: 0,
            },
            dedupe_found: 0,
        },
    );
    results.insert(
        "s1".to_string(),
        NodeExecResult {
            run: WorkflowNodeRun {
                node_id: "s1".into(),
                label: "SyncA".into(),
                kind: "task_sync".into(),
                status: "success".into(),
                duration_ms: 10,
                summary: "created 3".into(),
                error: None,
                branch_taken: None,
                strm_created: 3,
                strm_deleted: 1,
                changed_count: 4,
            },
            dedupe_found: 2,
        },
    );
    results.insert(
        "s2".to_string(),
        NodeExecResult {
            run: WorkflowNodeRun {
                node_id: "s2".into(),
                label: "SyncB".into(),
                kind: "task_sync".into(),
                status: "failed".into(),
                duration_ms: 5,
                summary: String::new(),
                error: Some("boom".into()),
                branch_taken: None,
                strm_created: 1,
                strm_deleted: 2,
                changed_count: 3,
            },
            dedupe_found: 5,
        },
    );

    let agg =
        UpstreamContext::aggregate(&[&e_trig, &e_ok, &e_fail, &e_missing], &results, &payload);
    assert!(!agg.ok);
    assert_eq!(agg.strm_created, 4);
    assert_eq!(agg.strm_deleted, 3);
    assert_eq!(agg.changed_count, 7);
    assert_eq!(agg.dedupe_found, 7);
    assert_eq!(agg.summaries, vec!["SyncA: created 3".to_string()]);

    // Duplicate active edges from the same source must not double-count counters or summaries.
    let e_ok_dup = WorkflowEdge {
        id: "e1_dup".into(),
        source: "s1".into(),
        source_port: "true".into(),
        target: "m".into(),
    };
    let dedup_agg = UpstreamContext::aggregate(&[&e_ok, &e_ok_dup], &results, &payload);
    assert!(dedup_agg.ok);
    assert_eq!(dedup_agg.strm_created, 3);
    assert_eq!(dedup_agg.strm_deleted, 1);
    assert_eq!(dedup_agg.changed_count, 4);
    assert_eq!(dedup_agg.dedupe_found, 2);
    assert_eq!(dedup_agg.summaries, vec!["SyncA: created 3".to_string()]);
}

#[test]
fn test_render_template_prevents_double_expansion_and_handles_brace_edge_cases() {
    let ctx = UpstreamContext {
        ok: true,
        strm_created: 9,
        summaries: vec!["NodeA: literal {{payload}} and {{strm_created}}".into()],
        trigger_payload: json!({"secret": "top-secret-token"}),
        ..Default::default()
    };

    // Placeholder syntax inside substituted values must remain literal rather than expanding again.
    let rendered = render_template(
        "name={{workflow_name}}|src={{trigger_source}}|sum={{summary}}",
        "WF {{payload}} {{summary}}",
        "Hook {{strm_created}}",
        &ctx,
    );
    assert_eq!(
        rendered,
        "name=WF {{payload}} {{summary}}|src=Hook {{strm_created}}|sum=NodeA: literal {{payload}} and {{strm_created}}"
    );

    // Nested braces, unclosed delimiters, and repeated placeholders render deterministically.
    assert_eq!(
        render_template("{{{workflow_name}}}", "Alpha", "Manual", &ctx),
        "{Alpha}"
    );
    assert_eq!(
        render_template("{{outer {{workflow_name}}}}", "Alpha", "Manual", &ctx),
        "{{outer Alpha}}"
    );
    assert_eq!(
        render_template("prefix {{workflow_name", "Alpha", "Manual", &ctx),
        "prefix {{workflow_name"
    );
    assert_eq!(
        render_template("no placeholders at all", "Alpha", "Manual", &ctx),
        "no placeholders at all"
    );
}

#[test]
fn test_eval_condition_null_payload_and_huge_threshold() {
    let null_ctx = UpstreamContext {
        ok: true,
        strm_created: 1,
        trigger_payload: serde_json::Value::Null,
        ..Default::default()
    };
    assert!(
        !eval_condition(
            &json!({"rule": "payload_contains", "keyword": "null"}),
            &null_ctx
        )
        .0
    );
    assert!(
        !eval_condition(
            &json!({"rule": "prev_strm_created_gte", "threshold": u64::MAX}),
            &null_ctx
        )
        .0
    );
}

#[test]
fn test_render_template_empty_placeholder_utf8_and_output_amplification_bound() {
    use super::render::MAX_RENDERED_TEMPLATE_BYTES;

    let ctx = UpstreamContext {
        ok: true,
        trigger_payload: json!({"msg": "中文载荷".repeat(256)}),
        ..Default::default()
    };

    assert_eq!(render_template("{{}}", "WF", "Manual", &ctx), "{{}}");
    assert_eq!(
        render_template("前{{workflow_name}}后", "中文名", "Manual", &ctx),
        "前中文名后"
    );

    // Repeating {{payload}} many times must stop at MAX_RENDERED_TEMPLATE_BYTES without panicking on UTF-8 boundaries.
    let amplified_tpl = "{{payload}}".repeat(200);
    let rendered = render_template(&amplified_tpl, "WF", "Manual", &ctx);
    assert!(rendered.ends_with("...(truncated)"));
    assert!(
        rendered.len() <= MAX_RENDERED_TEMPLATE_BYTES + "...(truncated)".len(),
        "rendered len {} exceeded cap",
        rendered.len()
    );
}
