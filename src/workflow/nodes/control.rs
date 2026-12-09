use super::super::template::{eval_condition, UpstreamContext};
use super::NodeExecOutput;
use anyhow::Result;
use serde_json::Value;
use std::time::Duration;

pub(crate) fn exec_condition(cfg: &Value, ctx: &UpstreamContext) -> Result<NodeExecOutput> {
    let (passed, desc) = eval_condition(cfg, ctx);
    let branch = if passed { "true" } else { "false" }.to_string();
    Ok(NodeExecOutput::passthrough(desc, Some(branch), ctx))
}

pub(crate) async fn exec_delay(cfg: &Value, ctx: &UpstreamContext) -> Result<NodeExecOutput> {
    let secs = cfg
        .get("seconds")
        .and_then(|v| v.as_u64())
        .unwrap_or(5)
        .min(3600);
    if secs > 0 {
        tokio::time::sleep(Duration::from_secs(secs)).await;
    }
    Ok(NodeExecOutput::passthrough(
        format!("已等待 {} 秒", secs),
        None,
        ctx,
    ))
}

pub(crate) fn exec_merge(ctx: &UpstreamContext) -> Result<NodeExecOutput> {
    Ok(NodeExecOutput::passthrough(
        format!(
            "汇合完成：累计 +{} / -{} STRM，变更 {}",
            ctx.strm_created, ctx.strm_deleted, ctx.changed_count
        ),
        None,
        ctx,
    ))
}
