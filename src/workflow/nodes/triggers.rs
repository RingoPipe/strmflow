use super::NodeExecOutput;
use crate::models::WorkflowNode;
use anyhow::Result;

pub(crate) fn exec_trigger(node: &WorkflowNode) -> Result<NodeExecOutput> {
    let cfg = &node.config;
    let detail = match node.kind.as_str() {
        "trigger_cron" => format!(
            "定时触发 ({})",
            cfg.get("cron").and_then(|v| v.as_str()).unwrap_or("-")
        ),
        "trigger_webhook" => "外部 Webhook 接口触发".to_string(),
        "trigger_event" => format!(
            "内部事件触发 ({})",
            cfg.get("event_type")
                .and_then(|v| v.as_str())
                .unwrap_or("-")
        ),
        _ => "手动触发".to_string(),
    };
    Ok(NodeExecOutput::with_summary(detail))
}
