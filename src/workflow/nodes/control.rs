use super::super::template::{eval_condition, UpstreamContext};
use super::NodeExecOutput;
use crate::engine::JobControl;
use anyhow::{bail, Result};
use serde_json::Value;
use std::time::Duration;

pub(crate) const MAX_DELAY_SECONDS: f64 = 3600.0;

pub(crate) fn parse_delay_seconds(cfg: &Value) -> f64 {
    let raw = cfg
        .get("seconds")
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite())
        .unwrap_or(5.0);
    raw.clamp(0.0, MAX_DELAY_SECONDS)
}

pub(crate) fn exec_condition(cfg: &Value, ctx: &UpstreamContext) -> Result<NodeExecOutput> {
    let (passed, desc) = eval_condition(cfg, ctx);
    let branch = if passed { "true" } else { "false" }.to_string();
    Ok(NodeExecOutput::passthrough(desc, Some(branch), ctx))
}

pub(crate) async fn exec_delay(
    cfg: &Value,
    ctx: &UpstreamContext,
    ctrl: &JobControl,
) -> Result<NodeExecOutput> {
    let secs = parse_delay_seconds(cfg);
    if secs > 0.0 {
        tokio::select! {
            biased;
            _ = ctrl.cancelled() => bail!("工作流已取消"),
            _ = tokio::time::sleep(Duration::from_secs_f64(secs)) => {}
        }
    }
    let summary = if (secs - secs.round()).abs() < 1e-9 {
        format!("已等待 {} 秒", secs.round() as u64)
    } else {
        format!("已等待 {:.2} 秒", secs)
    };
    Ok(NodeExecOutput::passthrough(summary, None, ctx))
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
