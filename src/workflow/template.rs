use super::nodes::NodeExecResult;
use crate::models::WorkflowEdge;
use serde_json::Value;
use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub(crate) struct UpstreamContext {
    pub ok: bool,
    pub strm_created: usize,
    pub strm_deleted: usize,
    pub changed_count: usize,
    pub dedupe_found: usize,
    pub summaries: Vec<String>,
    pub trigger_payload: Value,
}

impl UpstreamContext {
    pub(crate) fn aggregate(
        active_parents: &[&WorkflowEdge],
        results_by_node: &HashMap<String, NodeExecResult>,
        trigger_payload: &Value,
    ) -> Self {
        let mut ctx = Self {
            ok: true,
            trigger_payload: trigger_payload.clone(),
            ..Default::default()
        };
        for pe in active_parents {
            let Some(pr) = results_by_node.get(&pe.source) else {
                continue;
            };
            if pr.run.status == "failed" {
                ctx.ok = false;
            }
            ctx.strm_created += pr.run.strm_created;
            ctx.strm_deleted += pr.run.strm_deleted;
            ctx.changed_count += pr.run.changed_count;
            ctx.dedupe_found += pr.dedupe_found;
            if !pr.run.summary.is_empty() && !is_trigger_kind(&pr.run.kind) {
                ctx.summaries
                    .push(format!("{}: {}", pr.run.label, pr.run.summary));
            }
        }
        ctx
    }
}

pub(crate) fn render_template(
    tpl: &str,
    wf_name: &str,
    trigger_source: &str,
    ctx: &UpstreamContext,
) -> String {
    let summary = if ctx.summaries.is_empty() {
        "上游已完成".to_string()
    } else {
        ctx.summaries.join("；")
    };
    let payload_str = if ctx.trigger_payload.is_null() {
        String::new()
    } else {
        serde_json::to_string(&ctx.trigger_payload).unwrap_or_default()
    };
    tpl.replace("{{workflow_name}}", wf_name)
        .replace("{{trigger_source}}", trigger_source)
        .replace("{{summary}}", &summary)
        .replace("{{strm_created}}", &ctx.strm_created.to_string())
        .replace("{{strm_deleted}}", &ctx.strm_deleted.to_string())
        .replace("{{changed_count}}", &ctx.changed_count.to_string())
        .replace("{{dedupe_found}}", &ctx.dedupe_found.to_string())
        .replace("{{payload}}", &payload_str)
}

pub(crate) fn is_trigger_kind(kind: &str) -> bool {
    matches!(
        kind,
        "trigger_manual" | "trigger_cron" | "trigger_webhook" | "trigger_event"
    )
}

pub(crate) fn eval_condition(cfg: &Value, ctx: &UpstreamContext) -> (bool, String) {
    let rule = cfg
        .get("rule")
        .and_then(|v| v.as_str())
        .unwrap_or("prev_has_changes");
    let threshold = cfg.get("threshold").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
    let keyword = cfg
        .get("keyword")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();

    match rule {
        "prev_has_changes" => {
            let hit = ctx.changed_count > 0 || ctx.strm_created > 0 || ctx.strm_deleted > 0;
            (
                hit,
                format!(
                    "上游变更检测: +{} / -{} (总变更 {}) -> {}",
                    ctx.strm_created,
                    ctx.strm_deleted,
                    ctx.changed_count,
                    if hit { "True" } else { "False" }
                ),
            )
        }
        "prev_strm_created_gte" => {
            let hit = ctx.strm_created >= threshold;
            (
                hit,
                format!(
                    "新建 STRM {} >= {} -> {}",
                    ctx.strm_created,
                    threshold,
                    if hit { "True" } else { "False" }
                ),
            )
        }
        "prev_errors_empty" => {
            let hit = ctx.ok;
            (
                hit,
                format!("上游全部成功: {}", if hit { "True" } else { "False" }),
            )
        }
        "prev_dedupe_found" => {
            let hit = ctx.dedupe_found >= threshold.max(1);
            (
                hit,
                format!(
                    "发现重名/空项 {} >= {} -> {}",
                    ctx.dedupe_found,
                    threshold.max(1),
                    if hit { "True" } else { "False" }
                ),
            )
        }
        "payload_contains" => {
            let raw = serde_json::to_string(&ctx.trigger_payload).unwrap_or_default();
            let hit = !keyword.is_empty() && raw.to_lowercase().contains(&keyword.to_lowercase());
            (
                hit,
                format!(
                    "入参包含关键词 '{}' -> {}",
                    keyword,
                    if hit { "True" } else { "False" }
                ),
            )
        }
        "always_true" => (true, "恒为 True".to_string()),
        "always_false" => (false, "恒为 False".to_string()),
        _ => (false, format!("未知条件规则 '{}'", rule)),
    }
}

#[cfg(test)]
mod tests {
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
}
