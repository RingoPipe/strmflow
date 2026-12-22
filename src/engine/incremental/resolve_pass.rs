use super::super::overlay::{ResolvedCloudChange, StagedTreeOverlay};
use super::super::SyncCoordinator;
use super::{Pass1StagedBatch, Pass3ResolvedBatch, StagedChange};
use crate::db::BlockingReadDb;
use crate::gdrive::DriveChangeEntry;
use crate::job_control::JobControl;
use crate::models::*;
use crate::path_utils::AncestorPrefixSet;
use anyhow::{bail, Result};
use std::collections::{HashMap, HashSet};

const MAX_BACKFILL_CALLS_PER_BATCH: usize = 64;
const MAX_BACKFILL_HOPS_PER_NODE: usize = 32;

struct BackfillState {
    overlay: StagedTreeOverlay,
    backfill_calls: usize,
    backfilled_ancestors: usize,
    failed_parent_ids: HashSet<String>,
    processed_parent_ids: HashSet<String>,
}

pub(super) async fn stage_incremental_pass1(
    coord: &SyncCoordinator,
    drive_id: &str,
    base_token: &str,
    raw_changes: Vec<DriveChangeEntry>,
) -> Result<Option<Pass1StagedBatch>> {
    let drive_id_owned = drive_id.to_string();
    let base_token_owned = base_token.to_string();
    coord
        .db
        .run_blocking(move |db| {
            stage_incremental_pass1_blocking(&db, &drive_id_owned, &base_token_owned, raw_changes)
        })
        .await
}

fn stage_incremental_pass1_blocking(
    db: &BlockingReadDb,
    drive_id: &str,
    base_token: &str,
    raw_changes: Vec<DriveChangeEntry>,
) -> Result<Option<Pass1StagedBatch>> {
    let cur_token = db
        .get_drive(drive_id)?
        .map(|d| d.start_page_token)
        .unwrap_or_default();
    if cur_token != base_token {
        return Ok(None);
    }
    let self_upload_ids: Vec<&str> = raw_changes
        .iter()
        .filter_map(|ch| ch.node.as_ref().map(|n| n.id.as_str()))
        .collect();
    let self_uploads = db
        .get_self_upload_md5s_batch(&self_upload_ids)
        .unwrap_or_default();
    let filtered_raw: Vec<DriveChangeEntry> = raw_changes
        .into_iter()
        .filter(|ch| {
            ch.node.as_ref().is_none_or(|n| {
                !BlockingReadDb::is_self_upload_match(&self_uploads, &n.id, &n.md5_checksum)
            })
        })
        .collect();
    let coalesced = SyncCoordinator::coalesce_raw_changes(filtered_raw);
    let coalesced_len = coalesced.len();
    let coalesced_ids: Vec<&str> = coalesced.iter().map(|ch| ch.file_id.as_str()).collect();
    let mut old_snapshots = db.get_nodes_with_paths_batch(&coalesced_ids)?;
    let mut staged_alive: Vec<StagedChange> = Vec::new();
    let mut staged_deleted: Vec<StagedChange> = Vec::new();
    for ch in coalesced {
        let (old_node, old_path) = match old_snapshots.remove(&ch.file_id) {
            Some((n, p)) => (Some(n), p),
            None => (None, None),
        };
        let is_dir = ch
            .node
            .as_ref()
            .map(|n| n.is_dir)
            .or_else(|| old_node.as_ref().map(|o| o.is_dir))
            .unwrap_or(false);
        let (old_parent_id, old_name, old_md5, old_size) = old_node
            .as_ref()
            .map(|o| {
                (
                    o.parent_id.clone(),
                    o.name.clone(),
                    o.md5_checksum.clone(),
                    o.size,
                )
            })
            .unwrap_or_default();

        let sc = StagedChange {
            entry: ch,
            is_dir,
            old_path,
            old_parent_id,
            old_name,
            old_md5,
            old_size,
        };
        if sc.entry.removed_or_trashed {
            staged_deleted.push(sc);
        } else {
            staged_alive.push(sc);
        }
    }
    staged_alive.sort_by_key(|sc| !sc.is_dir);
    Ok(Some(Pass1StagedBatch {
        coalesced_len,
        staged_alive,
        staged_deleted,
    }))
}

pub(super) fn report_pass1_progress(
    coord: &SyncCoordinator,
    drive_name: &str,
    trigger_source: &str,
    inc_job_id: Option<&str>,
    raw_len: usize,
    coalesced_len: usize,
) {
    if let Some(jid) = inc_job_id {
        coord.update_job_progress(
            jid,
            format!("正在处理 {} 条归并变更...", coalesced_len),
            0,
            Some(coalesced_len),
        );
    }
    coord.emit_log(
        "INFO",
        trigger_source,
        format!(
            "网盘 '{}' 收到 {} 条变更（归并后 {} 条），开始两阶段路径解析...",
            drive_name, raw_len, coalesced_len
        ),
    );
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
        if ctrl.is_some_and(|c| c.is_cancelled()) {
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
        let remaining_hops = MAX_BACKFILL_HOPS_PER_NODE - hops;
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
        hops += walked_hops;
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
                hops += 1;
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

pub(super) async fn backfill_missing_ancestors(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    watch_acc: &GoogleAccount,
    staged_alive: &[StagedChange],
    dry_run: bool,
    ctrl: Option<&JobControl>,
) -> Result<(StagedTreeOverlay, Vec<Option<String>>)> {
    if ctrl.is_some_and(|c| c.is_cancelled()) {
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
        if ctrl.is_some_and(|c| c.is_cancelled()) {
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

fn partition_deleted_changes(
    overlay: &mut StagedTreeOverlay,
    mut staged_deleted: Vec<StagedChange>,
) -> (Vec<StagedChange>, Vec<String>) {
    staged_deleted.sort_by(|a, b| {
        let la = a.old_path.as_deref().map(|s| s.len()).unwrap_or(usize::MAX);
        let lb = b.old_path.as_deref().map(|s| s.len()).unwrap_or(usize::MAX);
        la.cmp(&lb)
    });

    let mut deleted_dir_ancestors = AncestorPrefixSet::new();
    let mut kept_deleted = Vec::with_capacity(staged_deleted.len());
    let mut deleted_dir_ids_to_count: Vec<String> = Vec::new();
    for sc in staged_deleted {
        let Some(ref op) = sc.old_path else {
            // Created & trashed within one debounce window (never existed in tree) -> clean no-op
            continue;
        };
        if deleted_dir_ancestors.has_strict_ancestor(op) {
            continue;
        }
        if sc.is_dir {
            deleted_dir_ids_to_count.push(sc.entry.file_id.clone());
            overlay.mark_deleted_dir(sc.entry.file_id.clone());
            deleted_dir_ancestors.insert(op);
        } else {
            overlay.mark_deleted_file(sc.entry.file_id.clone());
        }
        kept_deleted.push(sc);
    }
    (kept_deleted, deleted_dir_ids_to_count)
}

pub(super) async fn resolve_staged_changes_pass3(
    coord: &SyncCoordinator,
    drive_id: &str,
    base_token: &str,
    overlay: &mut StagedTreeOverlay,
    staged_alive: Vec<StagedChange>,
    staged_deleted: Vec<StagedChange>,
    initial_node_ids: &[Option<String>],
) -> Result<Option<Pass3ResolvedBatch>> {
    let (kept_deleted, deleted_dir_ids_to_count) =
        partition_deleted_changes(overlay, staged_deleted);

    let drive_id_owned = drive_id.to_string();
    let base_token_owned = base_token.to_string();
    let node_ids_owned = initial_node_ids.to_vec();
    let mut overlay_moved = std::mem::take(overlay);
    let (ov_back, cas_ok, final_paths, deleted_subtree_counts) = coord
        .db
        .run_blocking(move |bdb| {
            let cur_token = bdb
                .get_drive(&drive_id_owned)?
                .map(|d| d.start_page_token)
                .unwrap_or_default();
            if cur_token != base_token_owned {
                return Ok((overlay_moved, false, Vec::new(), HashMap::new()));
            }
            let final_paths =
                overlay_moved.resolve_node_paths_batch_cached(&bdb, &node_ids_owned)?;
            let mut counts = HashMap::with_capacity(deleted_dir_ids_to_count.len());
            for fid in deleted_dir_ids_to_count {
                let c = bdb.count_subtree_files(&fid).unwrap_or(0);
                counts.insert(fid, c);
            }
            Ok((overlay_moved, true, final_paths, counts))
        })
        .await?;
    *overlay = ov_back;
    if !cas_ok {
        return Ok(None);
    }

    let mut orphan_alive_count = 0usize;
    let mut resolved_changes = Vec::with_capacity(staged_alive.len() + kept_deleted.len());
    for (sc, new_path) in staged_alive.into_iter().zip(final_paths) {
        if new_path.is_none() && sc.entry.node.is_some() {
            orphan_alive_count += 1;
        }
        resolved_changes.push(ResolvedCloudChange {
            file_id: sc.entry.file_id,
            is_dir: sc.is_dir,
            old_path: sc.old_path,
            new_path,
            old_parent_id: sc.old_parent_id,
            old_name: sc.old_name,
            old_md5: sc.old_md5,
            old_size: sc.old_size,
            new_node: sc.entry.node,
            deleted_subtree_files: 0,
        });
    }
    for sc in kept_deleted {
        let deleted_subtree_files = if sc.is_dir {
            deleted_subtree_counts
                .get(&sc.entry.file_id)
                .copied()
                .unwrap_or(0)
        } else {
            0
        };
        resolved_changes.push(ResolvedCloudChange {
            file_id: sc.entry.file_id,
            is_dir: sc.is_dir,
            old_path: sc.old_path,
            new_path: None,
            old_parent_id: sc.old_parent_id,
            old_name: sc.old_name,
            old_md5: sc.old_md5,
            old_size: sc.old_size,
            new_node: None,
            deleted_subtree_files,
        });
    }
    Ok(Some(Pass3ResolvedBatch {
        resolved_changes,
        orphan_alive_count,
    }))
}
