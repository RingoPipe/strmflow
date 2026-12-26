use super::super::NodeExecOutput;
use super::config::{
    parse_dry_run, parse_duplicate_policy, parse_task_sync_mode, require_non_empty_field,
};
use super::report::{dry_run_suffix, ensure_sync_reports_ok};
use crate::engine::{JobControl, SyncCoordinator};
use crate::models::SyncTriggerMode;
use anyhow::{anyhow, bail, Result};
use serde_json::Value;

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
    let failure_summary = format!("任务「{}」增量同步{}", task.name, dry_run_suffix(dry_run));
    ensure_sync_reports_ok(&failure_summary, &reps)?;
    let matched = reps.into_iter().find(|r| r.task_id == task.id);
    let (c, d, m) = matched
        .map(|r| {
            (
                r.strm_created,
                r.strm_deleted,
                r.meta_downloaded
                    .saturating_add(r.meta_deleted_or_gc)
                    .saturating_add(r.strm_updated),
            )
        })
        .unwrap_or((0, 0, 0));
    Ok(NodeExecOutput {
        summary: format!(
            "任务「{}」增量同步：+{} / -{} STRM{}",
            task.name,
            c,
            d,
            dry_run_suffix(dry_run)
        ),
        branch_taken: None,
        strm_created: c,
        strm_deleted: d,
        changed_count: c.saturating_add(d).saturating_add(m),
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
    let dup_policy = parse_duplicate_policy(cfg);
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
    let changed = rep
        .strm_created
        .saturating_add(rep.strm_deleted)
        .saturating_add(rep.strm_updated)
        .saturating_add(rep.meta_downloaded)
        .saturating_add(rep.meta_deleted_or_gc);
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
        dry_run_suffix(dry_run)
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
    let task_id = require_non_empty_field(cfg, "task_id", "请先选择同步任务")?;
    let dry_run = parse_dry_run(cfg);
    let mode = parse_task_sync_mode(cfg);
    if mode == SyncTriggerMode::IncrementalApi {
        Box::pin(exec_task_sync_incremental(coord, task_id, dry_run, ctrl)).await
    } else {
        Box::pin(exec_task_sync_full(
            coord, task_id, mode, dry_run, cfg, ctrl,
        ))
        .await
    }
}
