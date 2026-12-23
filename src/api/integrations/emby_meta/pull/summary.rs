use super::super::types::{CloudMetaPullSummary, CloudMetaSyncPolicy};
use crate::metadata_transfer::MetaDownloadOutcome;

pub(super) fn format_empty_pull_note(
    policy: CloudMetaSyncPolicy,
    summary: &CloudMetaPullSummary,
) -> String {
    let mode_label = match policy {
        CloudMetaSyncPolicy::MissingOnly => "仅拉取缺失",
        CloudMetaSyncPolicy::Overwrite => "拉取并覆盖",
        CloudMetaSyncPolicy::None => "不拉取",
    };
    if summary.skipped_oversized > 0 {
        format!(
            "网盘元数据预拉取（{}）：无需拉取（已一致 {} 个，超限跳过 {} 个）",
            mode_label, summary.skipped_identical, summary.skipped_oversized
        )
    } else {
        format!(
            "网盘元数据预拉取（{}）：无需拉取（已一致 {} 个）",
            mode_label, summary.skipped_identical
        )
    }
}

fn format_pull_completion_note(summary: &CloudMetaPullSummary) -> String {
    let mut stat_parts = vec![format!(
        "成功 {} 个（新增 {} / 覆盖 {}）",
        summary.downloaded, summary.added, summary.overwritten
    )];
    if summary.skipped_identical > 0 {
        stat_parts.push(format!("已一致跳过 {} 个", summary.skipped_identical));
    }
    if summary.skipped_oversized > 0 {
        stat_parts.push(format!("超限跳过 {} 个", summary.skipped_oversized));
    }
    if summary.failed > 0 {
        stat_parts.push(format!("失败 {} 个", summary.failed));
    }
    format!("网盘元数据预拉取完成：{}", stat_parts.join("，"))
}

pub(super) fn apply_download_outcome(
    summary: &mut CloudMetaPullSummary,
    outcome: MetaDownloadOutcome,
) {
    summary.downloaded = outcome.downloaded;
    for (_, item) in &outcome.succeeded_items {
        if item.is_overwrite {
            summary.overwritten += 1;
        } else {
            summary.added += 1;
        }
    }
    summary.failed = outcome.errors.len();
    for (rel, err) in outcome.errors {
        summary
            .errors
            .push(format!("网盘元数据拉取失败 {}: {}", rel, err));
    }
    summary.messages.push(format_pull_completion_note(summary));
}
