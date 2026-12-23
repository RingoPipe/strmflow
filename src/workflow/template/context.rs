use super::super::nodes::NodeExecResult;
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

pub(crate) fn is_trigger_kind(kind: &str) -> bool {
    matches!(
        kind,
        "trigger_manual" | "trigger_cron" | "trigger_webhook" | "trigger_event"
    )
}
