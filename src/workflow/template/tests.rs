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
