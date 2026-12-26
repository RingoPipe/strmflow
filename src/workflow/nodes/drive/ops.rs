use super::super::NodeExecOutput;
use super::config::{parse_dedupe_options, parse_dry_run, require_non_empty_field};
use super::report::{dry_run_suffix, ensure_sync_reports_ok};
use crate::engine::{JobControl, SyncCoordinator};
use anyhow::{bail, Result};
use serde_json::Value;

pub(crate) async fn exec_drive_pull_tree(
    coord: &SyncCoordinator,
    cfg: &Value,
    ctrl: &JobControl,
) -> Result<NodeExecOutput> {
    let drive_id = require_non_empty_field(cfg, "drive_id", "请先选择目标网盘")?;
    let drv = coord
        .pull_drive_full_tree_with_control(drive_id, Some(ctrl))
        .await?;
    Ok(NodeExecOutput::with_summary(format!(
        "目录树拉取完成：{}（{} 节点）",
        drv.drive_name, drv.total_nodes
    )))
}

pub(crate) async fn exec_drive_incremental(
    coord: &SyncCoordinator,
    cfg: &Value,
    ctrl: &JobControl,
) -> Result<NodeExecOutput> {
    let drive_id = require_non_empty_field(cfg, "drive_id", "请先选择目标网盘")?;
    let dry_run = parse_dry_run(cfg);
    let reps = coord
        .run_drive_incremental_sync_with_control(
            drive_id,
            "WorkflowIncremental",
            dry_run,
            Some(ctrl),
        )
        .await?;
    let c: usize = reps
        .iter()
        .fold(0usize, |acc, r| acc.saturating_add(r.strm_created));
    let d: usize = reps
        .iter()
        .fold(0usize, |acc, r| acc.saturating_add(r.strm_deleted));
    let m: usize = reps.iter().fold(0usize, |acc, r| {
        acc.saturating_add(r.meta_downloaded)
            .saturating_add(r.meta_deleted_or_gc)
            .saturating_add(r.strm_updated)
    });
    let summary = format!(
        "网盘增量同步完成（{} 个任务）：+{} / -{} STRM{}",
        reps.len(),
        c,
        d,
        dry_run_suffix(dry_run)
    );
    ensure_sync_reports_ok(&summary, &reps)?;
    Ok(NodeExecOutput {
        summary,
        branch_taken: None,
        strm_created: c,
        strm_deleted: d,
        changed_count: c.saturating_add(d).saturating_add(m),
        dedupe_found: 0,
    })
}

pub(crate) async fn exec_drive_dedupe(
    coord: &SyncCoordinator,
    cfg: &Value,
    ctrl: &JobControl,
) -> Result<NodeExecOutput> {
    let drive_id = require_non_empty_field(cfg, "drive_id", "请先选择目标网盘")?;
    let opts = parse_dedupe_options(cfg);
    let rep = coord
        .reconcile_drive_duplicates_with_control(drive_id, &opts, Some(ctrl))
        .await?;
    let ops = rep
        .dirs_merged
        .saturating_add(rep.identical_files_trashed)
        .saturating_add(rep.mismatch_files_trashed)
        .saturating_add(rep.mismatch_files_renamed)
        .saturating_add(rep.zero_byte_files_trashed)
        .saturating_add(rep.empty_dirs_trashed);
    let found = ops.saturating_add(rep.mismatch_groups_skipped);
    let summary = format!(
        "{}整合：合并目录 {}，去重/冲突 {}/{}/{}，0B {}，空目录 {}",
        if rep.dry_run { "[预览] " } else { "" },
        rep.dirs_merged,
        rep.identical_files_trashed,
        rep.mismatch_files_trashed,
        rep.mismatch_files_renamed,
        rep.zero_byte_files_trashed,
        rep.empty_dirs_trashed
    );
    if !rep.errors.is_empty() {
        bail!(
            "{}（错误 {} 条：{}）",
            summary,
            rep.errors.len(),
            rep.errors[0]
        );
    }
    Ok(NodeExecOutput {
        summary,
        branch_taken: None,
        strm_created: 0,
        strm_deleted: 0,
        changed_count: ops,
        dedupe_found: found,
    })
}
