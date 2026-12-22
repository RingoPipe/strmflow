use super::NodeExecOutput;
use crate::engine::{JobControl, SyncCoordinator};
use crate::models::{
    DriveDedupeOptions, DuplicateStrmPolicy, SizeMismatchPolicy, SyncExecutionStats,
    SyncTriggerMode,
};
use anyhow::{anyhow, bail, Result};
use serde_json::Value;

fn ensure_sync_reports_ok(summary: &str, reps: &[SyncExecutionStats]) -> Result<()> {
    let total_errors: usize = reps.iter().map(|r| r.errors.len()).sum();
    let first_error = reps.iter().flat_map(|r| r.errors.iter()).next();
    let circuit_breaker_triggered = reps.iter().any(|r| r.circuit_breaker_triggered);

    match (circuit_breaker_triggered, first_error) {
        (false, None) => Ok(()),
        (false, Some(err)) => bail!("{}（错误 {} 条：{}）", summary, total_errors, err),
        (true, None) => bail!("{}（触发删除熔断保护，等待人工审批）", summary),
        (true, Some(err)) => bail!(
            "{}（触发删除熔断保护；错误 {} 条：{}）",
            summary,
            total_errors,
            err
        ),
    }
}

pub(crate) async fn exec_drive_pull_tree(
    coord: &SyncCoordinator,
    cfg: &Value,
    ctrl: &JobControl,
) -> Result<NodeExecOutput> {
    let drive_id = cfg
        .get("drive_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if drive_id.is_empty() {
        bail!("请先选择目标网盘");
    }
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
    let drive_id = cfg
        .get("drive_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let dry_run = cfg
        .get("dry_run")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if drive_id.is_empty() {
        bail!("请先选择目标网盘");
    }
    let reps = coord
        .run_drive_incremental_sync_with_control(
            drive_id,
            "WorkflowIncremental",
            dry_run,
            Some(ctrl),
        )
        .await?;
    let c: usize = reps.iter().map(|r| r.strm_created).sum();
    let d: usize = reps.iter().map(|r| r.strm_deleted).sum();
    let m: usize = reps
        .iter()
        .map(|r| r.meta_downloaded + r.meta_deleted_or_gc + r.strm_updated)
        .sum();
    let summary = format!(
        "网盘增量同步完成（{} 个任务）：+{} / -{} STRM{}",
        reps.len(),
        c,
        d,
        if dry_run { " [演练]" } else { "" }
    );
    ensure_sync_reports_ok(&summary, &reps)?;
    Ok(NodeExecOutput {
        summary,
        branch_taken: None,
        strm_created: c,
        strm_deleted: d,
        changed_count: c + d + m,
        dedupe_found: 0,
    })
}

pub(super) fn parse_dedupe_options(cfg: &Value) -> DriveDedupeOptions {
    let policy = match cfg
        .get("size_mismatch_policy")
        .and_then(|v| v.as_str())
        .unwrap_or("keep_largest")
    {
        "keep_newest_valid" => SizeMismatchPolicy::KeepNewestValid,
        "smart_by_type" => SizeMismatchPolicy::SmartByType,
        "rename_keep_all" => SizeMismatchPolicy::RenameKeepAll,
        "skip" => SizeMismatchPolicy::Skip,
        _ => SizeMismatchPolicy::KeepLargest,
    };
    DriveDedupeOptions {
        dry_run: cfg.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(true),
        path_prefix: cfg
            .get("path_prefix")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        merge_duplicate_dirs: cfg
            .get("merge_duplicate_dirs")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        dedupe_identical_files: cfg
            .get("dedupe_identical_files")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        size_mismatch_policy: policy,
        clean_zero_byte_files: cfg
            .get("clean_zero_byte_files")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        clean_empty_dirs: cfg
            .get("clean_empty_dirs")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        write_pool_id: cfg
            .get("write_pool_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        concurrency: cfg.get("concurrency").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
        allow_over_cap: cfg
            .get("allow_over_cap")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    }
}

pub(crate) async fn exec_drive_dedupe(
    coord: &SyncCoordinator,
    cfg: &Value,
    ctrl: &JobControl,
) -> Result<NodeExecOutput> {
    let drive_id = cfg
        .get("drive_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if drive_id.is_empty() {
        bail!("请先选择目标网盘");
    }
    let opts = parse_dedupe_options(cfg);
    let rep = coord
        .reconcile_drive_duplicates_with_control(drive_id, &opts, Some(ctrl))
        .await?;
    let ops = rep.dirs_merged
        + rep.identical_files_trashed
        + rep.mismatch_files_trashed
        + rep.mismatch_files_renamed
        + rep.zero_byte_files_trashed
        + rep.empty_dirs_trashed;
    let found = ops + rep.mismatch_groups_skipped;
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

async fn exec_task_sync_incremental(
    coord: &SyncCoordinator,
    task_id: &str,
    dry_run: bool,
    ctrl: &JobControl,
) -> Result<NodeExecOutput> {
    let task = coord
        .db
        .get_task(task_id)
        .await?
        .ok_or_else(|| anyhow!("任务 '{}' 不存在", task_id))?;
    if task.drive_id.is_empty() {
        bail!("该任务未绑定网盘，无法执行增量同步");
    }
    let reps = coord
        .run_drive_incremental_sync_with_control(
            &task.drive_id,
            "WorkflowIncremental",
            dry_run,
            Some(ctrl),
        )
        .await?;
    let failure_summary = format!(
        "任务「{}」增量同步{}",
        task.name,
        if dry_run { " [演练]" } else { "" }
    );
    ensure_sync_reports_ok(&failure_summary, &reps)?;
    let matched = reps.into_iter().find(|r| r.task_id == task.id);
    let (c, d, m) = matched
        .map(|r| {
            (
                r.strm_created,
                r.strm_deleted,
                r.meta_downloaded + r.meta_deleted_or_gc + r.strm_updated,
            )
        })
        .unwrap_or((0, 0, 0));
    Ok(NodeExecOutput {
        summary: format!(
            "任务「{}」增量同步：+{} / -{} STRM{}",
            task.name,
            c,
            d,
            if dry_run { " [演练]" } else { "" }
        ),
        branch_taken: None,
        strm_created: c,
        strm_deleted: d,
        changed_count: c + d + m,
        dedupe_found: 0,
    })
}

async fn exec_task_sync_full(
    coord: &SyncCoordinator,
    task_id: &str,
    mode: SyncTriggerMode,
    dry_run: bool,
    cfg: &Value,
    ctrl: &JobControl,
) -> Result<NodeExecOutput> {
    let dup_policy = match cfg
        .get("duplicate_policy")
        .and_then(|v| v.as_str())
        .unwrap_or("skip")
    {
        "force_generate" => DuplicateStrmPolicy::ForceGenerate,
        _ => DuplicateStrmPolicy::Skip,
    };
    let rep = coord
        .run_task_full_sync_with_policy_and_control(
            task_id,
            mode,
            false,
            dry_run,
            dup_policy,
            Some(ctrl),
        )
        .await?;
    let changed = rep.strm_created
        + rep.strm_deleted
        + rep.strm_updated
        + rep.meta_downloaded
        + rep.meta_deleted_or_gc;
    let mode_label = if mode == SyncTriggerMode::FullLocal {
        "扫本地"
    } else {
        "树同步"
    };
    let conflict_note = if rep.duplicate_conflicts_skipped > 0 {
        format!("（跳过重名冲突 {}）", rep.duplicate_conflicts_skipped)
    } else {
        String::new()
    };
    let summary = format!(
        "任务「{}」{}：+{} / -{} STRM{}{}",
        rep.task_name,
        mode_label,
        rep.strm_created,
        rep.strm_deleted,
        conflict_note,
        if dry_run { " [演练]" } else { "" }
    );
    ensure_sync_reports_ok(&summary, std::slice::from_ref(&rep))?;
    Ok(NodeExecOutput {
        summary,
        branch_taken: None,
        strm_created: rep.strm_created,
        strm_deleted: rep.strm_deleted,
        changed_count: changed,
        dedupe_found: rep.duplicate_conflicts_skipped,
    })
}

pub(crate) async fn exec_task_sync(
    coord: &SyncCoordinator,
    cfg: &Value,
    ctrl: &JobControl,
) -> Result<NodeExecOutput> {
    let task_id = cfg
        .get("task_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if task_id.is_empty() {
        bail!("请先选择同步任务");
    }
    let mode_str = cfg
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("full_tree");
    let dry_run = cfg
        .get("dry_run")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let mode = match mode_str {
        "full_local" => SyncTriggerMode::FullLocal,
        "incremental_api" => SyncTriggerMode::IncrementalApi,
        _ => SyncTriggerMode::FullTree,
    };
    if mode == SyncTriggerMode::IncrementalApi {
        Box::pin(exec_task_sync_incremental(coord, task_id, dry_run, ctrl)).await
    } else {
        Box::pin(exec_task_sync_full(
            coord, task_id, mode, dry_run, cfg, ctrl,
        ))
        .await
    }
}
