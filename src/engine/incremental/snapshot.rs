use super::super::locks::StrmDirLockGuard;
use super::super::overlay::{IncrementalApplySnapshot, ResolvedCloudChange, StagedTreeOverlay};
use super::super::task_apply::{DeferredApprovalTelemetry, TaskLocalApplyOutput};
use super::super::SyncCoordinator;
use super::downstream::PendingTaskDownstream;
use crate::db::BlockingReadDb;
use crate::gdrive::DriveChangeEntry;
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::Result;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IncrementalSyncStatus {
    Committed,
    EmptyChanges,
    MountHealthAborted,
    CasExhausted,
    Deferred,
}

pub(super) struct IncrementalSyncOutcome {
    pub(super) reports: Vec<SyncExecutionStats>,
    pub(super) status: IncrementalSyncStatus,
}

pub(in crate::engine) struct StagedChange {
    pub(in crate::engine) entry: DriveChangeEntry,
    pub(in crate::engine) is_dir: bool,
    pub(in crate::engine) old_path: Option<String>,
    pub(in crate::engine) old_parent_id: String,
    pub(in crate::engine) old_name: String,
    pub(in crate::engine) old_md5: String,
    pub(in crate::engine) old_size: i64,
}

pub(super) struct Pass1StagedBatch {
    pub(super) coalesced_len: usize,
    pub(super) staged_alive: Vec<StagedChange>,
    pub(super) staged_deleted: Vec<StagedChange>,
}

pub(super) struct Pass3ResolvedBatch {
    pub(super) resolved_changes: Vec<ResolvedCloudChange>,
    pub(super) orphan_alive_count: usize,
}

pub(super) struct StagedIncrementalWindow {
    pub(super) drive: DriveRecord,
    pub(super) acc: GoogleAccount,
    pub(super) base_token: String,
    pub(super) new_token: String,
    pub(super) overlay: StagedTreeOverlay,
    pub(super) resolved_changes: Vec<ResolvedCloudChange>,
    pub(super) defer_token_advance: bool,
    pub(super) rclone_hints: Vec<RcloneRefreshHint>,
    pub(super) alist_refresh_paths: Vec<(String, bool)>,
    pub(super) deferred_rclone_alist: bool,
}

pub(super) enum IncrementalWindowOutcome {
    Retry,
    Done(Vec<SyncExecutionStats>),
    Overflow {
        drive_name: String,
        err: anyhow::Error,
    },
    Ready(Box<StagedIncrementalWindow>),
}

pub(super) struct PlannedIncrementalTask {
    pub(super) task: SyncTask,
    pub(super) task_roots: Vec<PathBuf>,
    pub(super) local_out: TaskLocalApplyOutput,
}

pub(super) struct PreCommitTaskPlanAggregate {
    pub(super) planned_tasks: Vec<PlannedIncrementalTask>,
    pub(super) pending_approval_batches: Vec<PendingApprovalBatch>,
    pub(super) uploaded_meta_nodes: Vec<CloudNode>,
}

pub(super) struct TaskApplyAggregate {
    pub(super) all_reports: Vec<SyncExecutionStats>,
    pub(super) pending_downstream: Vec<PendingTaskDownstream>,
    pub(super) task_updates: Vec<(SyncTask, SyncExecutionStats)>,
    pub(super) delete_events: Vec<crate::db::IncrementalDeleteEvent>,
    pub(super) approval_telemetry: Vec<DeferredApprovalTelemetry>,
}

pub(super) struct IncrementalRunCtx<'a> {
    pub(super) drive_id: &'a str,
    pub(super) tasks: &'a [SyncTask],
    pub(super) cfg: &'a AppConfig,
    pub(super) trigger_source: &'a str,
    pub(super) dry_run: bool,
    pub(super) inc_job_id: Option<&'a str>,
    pub(super) effective_ctrl: Option<&'a Arc<JobControl>>,
}

impl<'a> IncrementalRunCtx<'a> {
    pub(super) fn ctrl_ref(&self) -> Option<&JobControl> {
        self.effective_ctrl.map(|c| c.as_ref())
    }
}

pub(super) struct IncrementalTaskTarget {
    pub(super) task: SyncTask,
    pub(super) fs_guard: Option<StrmDirLockGuard>,
    pub(super) task_roots: Vec<PathBuf>,
}

fn has_monitor_prefix_strictly_inside(ancestor_path: &str, monitor_prefixes: &[String]) -> bool {
    let anc = ancestor_path.trim_end_matches('/');
    monitor_prefixes.iter().any(|prefix| {
        let p = prefix.trim_end_matches('/');
        if anc.is_empty() {
            !p.is_empty()
        } else {
            p.len() > anc.len() && p.starts_with(anc) && p.as_bytes()[anc.len()] == b'/'
        }
    })
}

fn has_prunable_ancestor_id(
    db: &BlockingReadDb,
    drive_id: &str,
    overlay: &StagedTreeOverlay,
    file_id: &str,
    prunable_ancestor_ids: &HashSet<&str>,
    parent_cache: &mut HashMap<String, Option<String>>,
) -> bool {
    if prunable_ancestor_ids.is_empty() {
        return false;
    }
    let mut cur = file_id.to_string();
    let mut visited: HashSet<String> = HashSet::new();
    visited.insert(cur.clone());
    loop {
        let parent = if let Some(cached) = parent_cache.get(&cur) {
            cached.clone()
        } else {
            let resolved = match overlay.get_effective_node(db, &cur) {
                Ok(Some(node)) if !node.parent_id.is_empty() && node.id != drive_id => {
                    Some(node.parent_id)
                }
                _ => None,
            };
            parent_cache.insert(cur.clone(), resolved.clone());
            resolved
        };
        let Some(pid) = parent else {
            return false;
        };
        if prunable_ancestor_ids.contains(pid.as_str()) {
            return true;
        }
        if pid == drive_id || !visited.insert(pid.clone()) {
            return false;
        }
        cur = pid;
    }
}

pub(super) fn collect_enabled_task_monitor_prefixes(
    drive_name: &str,
    tasks: &[SyncTask],
) -> Vec<String> {
    let mut prefixes = Vec::new();
    let mut seen = HashSet::new();
    for task in tasks {
        if !task.enabled {
            continue;
        }
        for mapping in task.effective_mappings() {
            let prefix = SyncCoordinator::normalize_monitor_prefix(drive_name, &mapping.cloud_path);
            if seen.insert(prefix.clone()) {
                prefixes.push(prefix);
            }
        }
    }
    prefixes
}

#[cfg(test)]
pub(super) fn build_incremental_apply_snapshot(
    db: &BlockingReadDb,
    drive_id: &str,
    changes: &[ResolvedCloudChange],
    overlay: &StagedTreeOverlay,
) -> IncrementalApplySnapshot {
    let mut overlay_copy = overlay.clone();
    build_incremental_apply_snapshot_with_prefixes(db, drive_id, changes, &mut overlay_copy, None)
}

pub(super) fn build_incremental_apply_snapshot_with_prefixes(
    db: &BlockingReadDb,
    drive_id: &str,
    changes: &[ResolvedCloudChange],
    overlay: &mut StagedTreeOverlay,
    monitor_prefixes: Option<&[String]>,
) -> IncrementalApplySnapshot {
    let mut snapshot = IncrementalApplySnapshot::default();
    let mut eligible_dirs: Vec<(&str, &str)> = Vec::new();
    let mut sibling_queries: Vec<(String, String, String)> = Vec::new();

    for ch in changes {
        if ch.is_dir && ch.old_path != ch.new_path {
            if let Some(ref np) = ch.new_path {
                eligible_dirs.push((ch.file_id.as_str(), np.as_str()));
            }
        }
        if !ch.old_parent_id.is_empty()
            && !ch.old_name.is_empty()
            && (ch.new_path.is_none() || ch.old_path != ch.new_path)
        {
            sibling_queries.push((
                ch.old_parent_id.clone(),
                ch.old_name.clone(),
                ch.file_id.clone(),
            ));
        }
    }

    if !eligible_dirs.is_empty() {
        let mut dir_root_ids: Vec<String> = Vec::with_capacity(eligible_dirs.len());
        let mut seen_dir_ids: HashSet<&str> = HashSet::with_capacity(eligible_dirs.len());
        if let Some(prefixes) = monitor_prefixes {
            eligible_dirs.sort_by_key(|(_, path)| path.len());
            let mut prunable_ancestor_ids: HashSet<&str> =
                HashSet::with_capacity(eligible_dirs.len());
            let mut parent_cache: HashMap<String, Option<String>> = HashMap::new();
            for (file_id, new_path) in eligible_dirs {
                if has_prunable_ancestor_id(
                    db,
                    drive_id,
                    overlay,
                    file_id,
                    &prunable_ancestor_ids,
                    &mut parent_cache,
                ) {
                    continue;
                }
                if seen_dir_ids.insert(file_id) {
                    dir_root_ids.push(file_id.to_string());
                }
                if !has_monitor_prefix_strictly_inside(new_path, prefixes) {
                    prunable_ancestor_ids.insert(file_id);
                }
            }
        } else {
            for (file_id, _) in eligible_dirs {
                if seen_dir_ids.insert(file_id) {
                    dir_root_ids.push(file_id.to_string());
                }
            }
        }

        if let Ok(subtrees) =
            overlay.list_subtrees_files_with_rel_path_batch(db, drive_id, &dir_root_ids)
        {
            snapshot.dir_subtrees = subtrees;
        }
    }

    if !sibling_queries.is_empty() {
        if let Ok(siblings) = overlay.find_surviving_siblings_batch(db, drive_id, &sibling_queries)
        {
            snapshot.surviving_siblings = siblings;
        }
    }

    snapshot
}

pub(super) async fn build_cas_apply_snapshot(
    coord: &SyncCoordinator,
    drive_id: &str,
    base_token: &str,
    resolved_changes: &mut Vec<ResolvedCloudChange>,
    overlay: &mut StagedTreeOverlay,
    monitor_prefixes: Vec<String>,
) -> Result<Option<IncrementalApplySnapshot>> {
    let drive_id_owned = drive_id.to_string();
    let base_token_owned = base_token.to_string();
    let changes_moved = std::mem::take(resolved_changes);
    let mut ov_moved = std::mem::take(overlay);
    let (changes_back, ov_back, snapshot_opt) = coord
        .db
        .run_blocking(move |bdb| {
            let cur_token = bdb
                .get_drive(&drive_id_owned)?
                .map(|d| d.start_page_token)
                .unwrap_or_default();
            if cur_token != base_token_owned {
                return Ok((changes_moved, ov_moved, None));
            }
            let snap = build_incremental_apply_snapshot_with_prefixes(
                &bdb,
                &drive_id_owned,
                &changes_moved,
                &mut ov_moved,
                Some(&monitor_prefixes),
            );
            Ok((changes_moved, ov_moved, Some(snap)))
        })
        .await?;
    *resolved_changes = changes_back;
    *overlay = ov_back;
    Ok(snapshot_opt)
}
