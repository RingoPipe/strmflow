use crate::engine::incremental::StagedChange;
use crate::engine::overlay::StagedTreeOverlay;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::{bail, Result};
use std::collections::HashSet;

const MAX_BACKFILL_CALLS_PER_BATCH: usize = 64;
const MAX_BACKFILL_HOPS_PER_NODE: usize = 32;

struct BackfillState {
    overlay: StagedTreeOverlay,
    backfill_calls: usize,
    backfilled_ancestors: usize,
    failed_parent_ids: HashSet<String>,
    processed_parent_ids: HashSet<String>,
}

async fn fetch_ancestor_node_cancellable(
    coord: &SyncCoordinator,
    watch_acc: &GoogleAccount,
    drive: &DriveRecord,
    fetch_pid: &str,
    ctrl: Option<&JobControl>,
) -> Result<Result<Option<CloudNode>, anyhow::Error>> {
    let gdrive_drive = coord.gdrive.drive();
    let fetch_fut = gdrive_drive.fetch_file_node_by_id(
        watch_acc,
        &drive.drive_id,
        drive.is_team_drive,
        fetch_pid,
    );
    if let Some(c) = ctrl {
        if c.is_cancelled() {
            bail!("任务已取消");
        }
        tokio::select! {
            biased;
            _ = c.cancelled() => bail!("任务已取消"),
            res = fetch_fut => Ok(res),
        }
    } else {
        Ok(fetch_fut.await)
    }
}

async fn backfill_single_node_ancestors(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    watch_acc: &GoogleAccount,
    start_parent_id: &str,
    ctrl: Option<&JobControl>,
    state: &mut BackfillState,
) -> Result<()> {
    let mut cur_pid = start_parent_id.to_string();
    let mut hops = 0usize;
    let mut local_visited: HashSet<String> = HashSet::new();
    let mut walk_pids: Vec<(String, bool)> = Vec::new();
    let mut chain_completed = false;

    while !cur_pid.is_empty()
        && cur_pid != drive.drive_id
        && hops < MAX_BACKFILL_HOPS_PER_NODE
        && state.backfill_calls < MAX_BACKFILL_CALLS_PER_BATCH
    {
        if ctrl.is_some_and(JobControl::is_cancelled) {
            bail!("任务已取消");
        }
        if state.failed_parent_ids.contains(&cur_pid)
            || state.overlay.has_resolved_path(&cur_pid)
            || state.processed_parent_ids.contains(&cur_pid)
            || !local_visited.insert(cur_pid.clone())
        {
            chain_completed = true;
            break;
        }
        let drive_id_q = drive.drive_id.clone();
        let cur_pid_q = cur_pid.clone();
        let failed_q = state.failed_parent_ids.clone();
        let remaining_hops = MAX_BACKFILL_HOPS_PER_NODE.saturating_sub(hops);
        let had_full_budget = remaining_hops == MAX_BACKFILL_HOPS_PER_NODE;
        let overlay_moved = std::mem::take(&mut state.overlay);
        let (ov_back, missing_pid, walked_hops) = coord
            .db
            .run_blocking(move |bdb| {
                let (missing, walked) = overlay_moved.find_first_missing_ancestor(
                    &bdb,
                    &drive_id_q,
                    &cur_pid_q,
                    remaining_hops,
                    &failed_q,
                )?;
                Ok((overlay_moved, missing, walked))
            })
            .await?;
        state.overlay = ov_back;
        hops = hops.saturating_add(walked_hops);
        let Some(fetch_pid) = missing_pid else {
            walk_pids.push((cur_pid.clone(), had_full_budget));
            if walked_hops < remaining_hops {
                chain_completed = true;
            }
            break;
        };
        if state.failed_parent_ids.contains(&fetch_pid)
            || state.processed_parent_ids.contains(&fetch_pid)
            || (fetch_pid != cur_pid && !local_visited.insert(fetch_pid.clone()))
        {
            walk_pids.push((cur_pid.clone(), had_full_budget));
            chain_completed = true;
            break;
        }
        state.backfill_calls += 1;
        let fetch_res =
            fetch_ancestor_node_cancellable(coord, watch_acc, drive, &fetch_pid, ctrl).await?;
        match fetch_res {
            Ok(Some(parent_node)) => {
                let next_pid = parent_node.parent_id.clone();
                state.overlay.upsert_backfilled_ancestor(parent_node);
                state.backfilled_ancestors += 1;
                walk_pids.push((cur_pid.clone(), had_full_budget));
                if fetch_pid != cur_pid {
                    walk_pids.push((fetch_pid, false));
                }
                cur_pid = next_pid;
                hops = hops.saturating_add(1);
            }
            Ok(None) | Err(_) => {
                state.failed_parent_ids.insert(fetch_pid);
                walk_pids.push((cur_pid.clone(), had_full_budget));
                chain_completed = true;
                break;
            }
        }
    }
    if cur_pid.is_empty() || cur_pid == drive.drive_id {
        chain_completed = true;
    }
    for (pid, had_full_budget) in walk_pids {
        if chain_completed || had_full_budget {
            state.processed_parent_ids.insert(pid);
        }
    }
    Ok(())
}

pub(in crate::engine::incremental) async fn backfill_missing_ancestors(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    watch_acc: &GoogleAccount,
    staged_alive: &[StagedChange],
    dry_run: bool,
    ctrl: Option<&JobControl>,
) -> Result<(StagedTreeOverlay, Vec<Option<String>>)> {
    if ctrl.is_some_and(JobControl::is_cancelled) {
        bail!("任务已取消");
    }
    let mut overlay = StagedTreeOverlay::default();
    for sc in staged_alive {
        if let Some(ref node) = sc.entry.node {
            overlay.upsert(node.clone());
        }
    }

    let initial_node_ids: Vec<Option<String>> = staged_alive
        .iter()
        .map(|sc| sc.entry.node.as_ref().map(|n| n.id.clone()))
        .collect();
    let (overlay, initial_paths) = {
        let ids = initial_node_ids.clone();
        coord
            .db
            .run_blocking(move |bdb| {
                let paths = overlay.resolve_node_paths_batch_cached(&bdb, &ids)?;
                Ok((overlay, paths))
            })
            .await?
    };

    let mut state = BackfillState {
        overlay,
        backfill_calls: 0,
        backfilled_ancestors: 0,
        failed_parent_ids: HashSet::new(),
        processed_parent_ids: HashSet::new(),
    };

    for (idx, sc) in staged_alive.iter().enumerate() {
        if ctrl.is_some_and(JobControl::is_cancelled) {
            bail!("任务已取消");
        }
        if state.backfill_calls >= MAX_BACKFILL_CALLS_PER_BATCH {
            break;
        }
        let Some(ref node) = sc.entry.node else {
            continue;
        };
        if initial_paths.get(idx).and_then(|p| p.as_ref()).is_some() {
            continue;
        }
        backfill_single_node_ancestors(coord, drive, watch_acc, &node.parent_id, ctrl, &mut state)
            .await?;
    }

    if state.backfilled_ancestors > 0 && !dry_run {
        coord.emit_log(
            "INFO",
            "TreeHealth",
            format!(
                "网盘 '{}' 增量更新主动回查补齐了 {} 个缺失祖先目录节点",
                drive.drive_name, state.backfilled_ancestors
            ),
        );
    }
    Ok((state.overlay, initial_node_ids))
}
