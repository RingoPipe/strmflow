use super::NodeExecOutput;
use crate::engine::media_catalog::run_media_migration_rule;
use crate::engine::SyncCoordinator;
use anyhow::{anyhow, Result};

pub(super) async fn exec_media_migrate(
    coord: &SyncCoordinator,
    cfg: &serde_json::Value,
) -> Result<NodeExecOutput> {
    let rule_id = cfg
        .get("rule_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if rule_id.is_empty() {
        return Err(anyhow!("media_migrate 节点缺少必填字段 rule_id"));
    }
    let dry_run = cfg
        .get("dry_run")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let report = run_media_migration_rule(coord, rule_id, dry_run).await?;
    let summary = if dry_run {
        format!(
            "模拟演练规则「{}」：命中 {} 项可归档媒体",
            report.rule_name, report.matched_count
        )
    } else if report.approval_batch_id.is_some() {
        format!(
            "规则「{}」命中 {} 项，已生成待办审批",
            report.rule_name, report.matched_count
        )
    } else {
        format!(
            "规则「{}」命中 {} 项，已自动迁移 {} 项（错误 {}）",
            report.rule_name,
            report.matched_count,
            report.executed_count,
            report.errors.len()
        )
    };
    if !report.errors.is_empty() {
        return Err(anyhow!("{}；首条错误: {}", summary, report.errors[0]));
    }
    Ok(NodeExecOutput {
        summary,
        branch_taken: None,
        strm_created: report.executed_count,
        strm_deleted: 0,
        changed_count: report.matched_count,
        dedupe_found: 0,
    })
}
