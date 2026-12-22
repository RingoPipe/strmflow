use super::SyncCoordinator;
use crate::gdrive::PoolCallCtx;
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

const MAX_REPORT_ACTIONS: usize = 300;

/// Acquires an owned semaphore permit while honoring pause/cancel controls.
/// Parks permit-free while paused, races cancellation against permit acquisition,
/// and drops the permit to re-park if a pause arrives during acquisition.
pub(super) async fn acquire_permit_cancellable(
    sem: &Arc<Semaphore>,
    control: Option<&JobControl>,
) -> Result<Option<tokio::sync::OwnedSemaphorePermit>> {
    let Some(ctrl) = control else {
        return Ok(Some(sem.clone().acquire_owned().await?));
    };
    loop {
        if ctrl.wait_if_paused_or_cancelled().await {
            return Ok(None);
        }
        let permit = tokio::select! {
            biased;
            _ = ctrl.cancelled() => return Ok(None),
            res = sem.clone().acquire_owned() => res?,
        };
        if ctrl.is_cancelled() {
            drop(permit);
            return Ok(None);
        }
        if ctrl.is_paused() {
            drop(permit);
            continue;
        }
        return Ok(Some(permit));
    }
}

#[derive(Clone, Copy)]
enum FileOpCounter {
    ZeroByte,
    Identical,
    MismatchTrash,
}

enum PlannedFileOp {
    Trash {
        node_id: String,
        fpath: String,
        hint_path: String,
        hint_is_dir: bool,
        hint_is_deleted: bool,
        action_kind: &'static str,
        detail: String,
        err_prefix: &'static str,
        counter: FileOpCounter,
    },
    Rename {
        node_id: String,
        fpath: String,
        ppath: String,
        new_name: String,
        detail: String,
    },
}

struct DedupePoolConfig {
    read_accts: Arc<Vec<GoogleAccount>>,
    read_pkey: String,
    read_strat: PoolScheduleStrategy,
    read_cd: u64,
    write_accts: Arc<Vec<GoogleAccount>>,
    write_pkey: String,
    write_strat: PoolScheduleStrategy,
    write_cd: u64,
    eff_conc: usize,
}

struct DedupeRunCtx<'a> {
    drive: &'a DriveRecord,
    pool: &'a DedupePoolConfig,
    control: Option<&'a JobControl>,
    job_id: Option<&'a str>,
}

struct MovedChild {
    id: String,
    name: String,
    is_dir: bool,
    path: String,
}

struct DirMergeTarget<'a> {
    pid: &'a str,
    name: &'a str,
    group_path: &'a str,
    primary_id: &'a str,
}

struct DirMergeWork {
    dir_groups: HashMap<(String, String), HashSet<String>>,
    worklist: BTreeSet<(usize, String, String, String)>,
}

struct FilePlanGroup<'a> {
    ppath: &'a str,
    pid: &'a str,
    name: &'a str,
    fpath: &'a str,
}

struct FilePlanAcc {
    sibling_names_cache: HashMap<String, HashSet<String>>,
    planned_file_ops: Vec<PlannedFileOp>,
    planned_removed_ids: HashSet<String>,
}

fn path_in_scope(scope_prefix: &str, scope_child_prefix: &str, path: &str) -> bool {
    path == scope_prefix || path.starts_with(scope_child_prefix)
}

struct DedupeGraphState {
    drive_id: String,
    scope_prefix: String,
    scope_child_prefix: String,
    nodes_map: HashMap<String, CloudNode>,
    children_by_parent: HashMap<String, HashSet<String>>,
    path_cache: HashMap<String, (String, usize)>,
    failed_dirs: HashSet<String>,
    report: DriveDedupeReport,
    rclone_hints: Vec<RcloneRefreshHint>,
}

impl DedupeGraphState {
    fn new(drive: &DriveRecord, nodes_vec: Vec<CloudNode>, opts: &DriveDedupeOptions) -> Self {
        let nodes_map: HashMap<String, CloudNode> =
            nodes_vec.into_iter().map(|n| (n.id.clone(), n)).collect();
        let mut children_by_parent: HashMap<String, HashSet<String>> = HashMap::new();
        for n in nodes_map.values() {
            if n.id == drive.drive_id {
                continue;
            }
            children_by_parent
                .entry(n.parent_id.clone())
                .or_default()
                .insert(n.id.clone());
        }
        let drive_root_path = format!("/{}", drive.drive_name.trim_matches('/'));
        let scope_prefix = if opts.path_prefix.trim().is_empty() || opts.path_prefix.trim() == "/" {
            drive_root_path
        } else {
            SyncCoordinator::normalize_monitor_prefix(&drive.drive_name, &opts.path_prefix)
        };
        let scope_child_prefix = format!("{}/", scope_prefix.trim_end_matches('/'));

        Self {
            drive_id: drive.drive_id.clone(),
            scope_prefix,
            scope_child_prefix,
            nodes_map,
            children_by_parent,
            path_cache: HashMap::new(),
            failed_dirs: HashSet::new(),
            report: DriveDedupeReport {
                drive_id: drive.drive_id.clone(),
                drive_name: drive.drive_name.clone(),
                dry_run: opts.dry_run,
                ..Default::default()
            },
            rclone_hints: Vec::new(),
        }
    }

    fn in_scope(&self, path: &str) -> bool {
        path_in_scope(&self.scope_prefix, &self.scope_child_prefix, path)
    }

    fn strictly_under_scope(&self, path: &str) -> bool {
        path.starts_with(&self.scope_child_prefix)
    }

    fn push_action(&mut self, kind: &str, path: String, node_id: String, detail: String) {
        if self.report.actions.len() < MAX_REPORT_ACTIONS {
            self.report.actions.push(DedupeActionItem {
                kind: kind.to_string(),
                path,
                node_id,
                detail,
            });
        }
    }

    fn resolve_path(&mut self, node_id: &str) -> (String, usize) {
        SyncCoordinator::resolve_path_cached(&self.nodes_map, &mut self.path_cache, node_id)
    }

    fn init_dir_merge_work(&mut self) -> DirMergeWork {
        let mut dir_groups: HashMap<(String, String), HashSet<String>> = HashMap::new();
        for n in self.nodes_map.values() {
            if n.id == self.drive_id || !n.is_dir || self.failed_dirs.contains(&n.id) {
                continue;
            }
            dir_groups
                .entry((n.parent_id.clone(), n.name.clone()))
                .or_default()
                .insert(n.id.clone());
        }

        // Depth-ordered worklist keyed by (pdepth, ppath, name, pid)
        let mut worklist: BTreeSet<(usize, String, String, String)> = BTreeSet::new();
        for ((pid, name), ids) in &dir_groups {
            if ids.len() <= 1 {
                continue;
            }
            let (ppath, pdepth) = self.resolve_path(pid);
            let group_path = format!("{}/{}", ppath.trim_end_matches('/'), name);
            if !self.in_scope(&group_path) {
                continue;
            }
            worklist.insert((pdepth, ppath, name.clone(), pid.clone()));
        }

        DirMergeWork {
            dir_groups,
            worklist,
        }
    }

    fn init_empty_dirs_by_depth(&mut self) -> BTreeMap<usize, BTreeSet<(String, String)>> {
        let mut empty_by_depth: BTreeMap<usize, BTreeSet<(String, String)>> = BTreeMap::new();
        let candidate_ids: Vec<String> = self
            .nodes_map
            .values()
            .filter(|n| {
                n.is_dir
                    && n.id != self.drive_id
                    && !self.failed_dirs.contains(&n.id)
                    && self.children_by_parent.get(&n.id).map_or(0, HashSet::len) == 0
            })
            .map(|n| n.id.clone())
            .collect();
        for nid in candidate_ids {
            let (dpath, depth) = self.resolve_path(&nid);
            if self.strictly_under_scope(&dpath) {
                empty_by_depth
                    .entry(depth)
                    .or_default()
                    .insert((dpath, nid));
            }
        }
        empty_by_depth
    }

    fn sort_dir_merge_candidates(&self, ids: &mut [String]) {
        ids.sort_by(|a, b| {
            let ca = self.children_by_parent.get(a).map_or(0, HashSet::len);
            let cb = self.children_by_parent.get(b).map_or(0, HashSet::len);
            let ma = self.nodes_map.get(a).map(|n| n.modified_time).unwrap_or(0);
            let mb = self.nodes_map.get(b).map(|n| n.modified_time).unwrap_or(0);
            cb.cmp(&ca).then_with(|| mb.cmp(&ma)).then_with(|| a.cmp(b))
        });
    }

    fn finalize_merged_secondary_dir(
        &mut self,
        target: &DirMergeTarget<'_>,
        sec_id: String,
        work: &mut DirMergeWork,
    ) {
        self.nodes_map.remove(&sec_id);
        self.path_cache.remove(&sec_id);
        self.children_by_parent.remove(&sec_id);
        if let Some(parent_children) = self.children_by_parent.get_mut(target.pid) {
            parent_children.remove(&sec_id);
        }
        if let Some(g) = work
            .dir_groups
            .get_mut(&(target.pid.to_string(), target.name.to_string()))
        {
            g.remove(&sec_id);
        }
        self.report.duplicate_dirs_trashed += 1;
        self.push_action(
            "trash_dup_dir",
            target.group_path.to_string(),
            sec_id,
            format!("已合并进主目录 {} 并移入回收站", target.primary_id),
        );
    }

    /// Shared in-memory graph update for a moved child in Step 1 (used by both dry-run and live paths).
    fn apply_moved_child(
        &mut self,
        child: MovedChild,
        sec_id: &str,
        primary_id: &str,
        work: &mut DirMergeWork,
    ) {
        if let Some(entry) = self.nodes_map.get_mut(&child.id) {
            entry.parent_id = primary_id.to_string();
        }
        if let Some(sec_set) = self.children_by_parent.get_mut(sec_id) {
            sec_set.remove(&child.id);
        }
        self.children_by_parent
            .entry(primary_id.to_string())
            .or_default()
            .insert(child.id.clone());

        if child.is_dir && !self.failed_dirs.contains(&child.id) {
            let old_key = (sec_id.to_string(), child.name.clone());
            if let Some(old_group) = work.dir_groups.get_mut(&old_key) {
                old_group.remove(&child.id);
                if old_group.is_empty() {
                    work.dir_groups.remove(&old_key);
                }
            }
            let new_key = (primary_id.to_string(), child.name.clone());
            let new_group = work.dir_groups.entry(new_key).or_default();
            new_group.insert(child.id.clone());
            if new_group.len() > 1 {
                let (prim_path, prim_depth) = self.resolve_path(primary_id);
                let sub_group_path = format!("{}/{}", prim_path.trim_end_matches('/'), child.name);
                if self.in_scope(&sub_group_path) {
                    work.worklist.insert((
                        prim_depth,
                        prim_path,
                        child.name,
                        primary_id.to_string(),
                    ));
                }
            }
        }

        self.report.children_moved += 1;
        self.push_action(
            "move_child",
            child.path,
            child.id,
            format!("从重复目录 {} 移入主目录 {}", sec_id, primary_id),
        );
    }

    /// Shared in-memory graph update for a trashed or renamed file in Steps 2/3 (used by both dry-run and live paths).
    fn apply_file_op_success(&mut self, op: PlannedFileOp) {
        match op {
            PlannedFileOp::Trash {
                node_id,
                fpath,
                hint_path,
                hint_is_dir,
                hint_is_deleted,
                action_kind,
                detail,
                counter,
                ..
            } => {
                if let Some(removed_node) = self.nodes_map.remove(&node_id) {
                    if let Some(siblings) = self.children_by_parent.get_mut(&removed_node.parent_id)
                    {
                        siblings.remove(&node_id);
                    }
                }
                self.path_cache.remove(&node_id);
                match counter {
                    FileOpCounter::ZeroByte => self.report.zero_byte_files_trashed += 1,
                    FileOpCounter::Identical => self.report.identical_files_trashed += 1,
                    FileOpCounter::MismatchTrash => self.report.mismatch_files_trashed += 1,
                }
                self.rclone_hints.push(RcloneRefreshHint {
                    path: hint_path,
                    is_dir: hint_is_dir,
                    is_deleted: hint_is_deleted,
                });
                self.push_action(action_kind, fpath, node_id, detail);
            }
            PlannedFileOp::Rename {
                node_id,
                fpath,
                ppath,
                new_name,
                detail,
            } => {
                if let Some(entry) = self.nodes_map.get_mut(&node_id) {
                    entry.name = new_name;
                }
                self.path_cache.remove(&node_id);
                self.report.mismatch_files_renamed += 1;
                self.rclone_hints.push(RcloneRefreshHint {
                    path: ppath,
                    is_dir: true,
                    is_deleted: false,
                });
                self.push_action("rename_conflict_file", fpath, node_id, detail);
            }
        }
    }

    /// Shared in-memory graph update for a pruned empty directory in Step 4 (used by both dry-run and live paths).
    fn apply_pruned_empty_dir(
        &mut self,
        did: String,
        dpath: String,
        empty_by_depth: &mut BTreeMap<usize, BTreeSet<(String, String)>>,
    ) {
        if let Some(removed_node) = self.nodes_map.remove(&did) {
            self.path_cache.remove(&did);
            self.children_by_parent.remove(&did);
            let pid = removed_node.parent_id;
            if let Some(parent_children) = self.children_by_parent.get_mut(&pid) {
                parent_children.remove(&did);
            }
            let parent_now_empty = self.children_by_parent.get(&pid).map_or(0, HashSet::len) == 0;
            let parent_is_prunable = parent_now_empty
                && self.nodes_map.get(&pid).is_some_and(|p| {
                    p.is_dir && p.id != self.drive_id && !self.failed_dirs.contains(&p.id)
                });
            if parent_is_prunable {
                let (ppath, pdepth) = self.resolve_path(&pid);
                if self.strictly_under_scope(&ppath) {
                    empty_by_depth
                        .entry(pdepth)
                        .or_default()
                        .insert((ppath, pid));
                }
            }
        }
        self.report.empty_dirs_trashed += 1;
        self.rclone_hints.push(RcloneRefreshHint {
            path: dpath.clone(),
            is_dir: true,
            is_deleted: true,
        });
        self.push_action(
            "trash_empty_dir",
            dpath,
            did,
            "空目录移入回收站".to_string(),
        );
    }

    fn collect_sibling_names(&self, pid: &str) -> HashSet<String> {
        let Some(cids) = self.children_by_parent.get(pid) else {
            return HashSet::new();
        };
        cids.iter()
            .filter_map(|cid| self.nodes_map.get(cid).map(|n| n.name.clone()))
            .collect()
    }

    fn count_remaining_duplicate_groups(&mut self) -> usize {
        let mut rem_groups: HashMap<(String, String, bool), usize> = HashMap::new();
        let Self {
            drive_id,
            scope_prefix,
            scope_child_prefix,
            nodes_map,
            path_cache,
            ..
        } = self;
        for n in nodes_map.values() {
            if n.id == *drive_id {
                continue;
            }
            let (npath, _) =
                SyncCoordinator::resolve_node_path_with_dir_cache(nodes_map, path_cache, n);
            if !path_in_scope(scope_prefix, scope_child_prefix, &npath) {
                continue;
            }
            *rem_groups
                .entry((n.parent_id.clone(), n.name.clone(), n.is_dir))
                .or_insert(0) += 1;
        }
        rem_groups.values().filter(|&&c| c > 1).count()
    }
}

impl SyncCoordinator {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn execute_dedupe_on_nodes(
        &self,
        drive: &DriveRecord,
        read_accts: Arc<Vec<GoogleAccount>>,
        read_pkey: String,
        read_strat: PoolScheduleStrategy,
        read_cd: u64,
        write_accts: Arc<Vec<GoogleAccount>>,
        write_pkey: String,
        write_strat: PoolScheduleStrategy,
        write_cd: u64,
        write_conc: usize,
        nodes_vec: Vec<CloudNode>,
        opts: &DriveDedupeOptions,
        control: Option<&JobControl>,
        job_id: Option<&str>,
    ) -> Result<(DriveDedupeReport, Vec<RcloneRefreshHint>)> {
        let t0 = Instant::now();
        if opts.dry_run {
            let drive_bg = drive.clone();
            let opts_bg = opts.clone();
            let dry_ctrl = control.map(|c| {
                let child = Arc::new(JobControl::new());
                c.link_child(&child);
                child
            });
            let (mut report, rclone_hints) = tokio::task::spawn_blocking(move || {
                Self::execute_dedupe_dry_run(&drive_bg, nodes_vec, &opts_bg, dry_ctrl.as_deref())
            })
            .await
            .map_err(|e| anyhow::anyhow!("执行去重预览异常: {}", e))?;
            report.duration_ms = t0.elapsed().as_millis();
            return Ok((report, rclone_hints));
        }

        let drive_bg = drive.clone();
        let opts_bg = opts.clone();
        let mut state = tokio::task::spawn_blocking(move || {
            DedupeGraphState::new(&drive_bg, nodes_vec, &opts_bg)
        })
        .await
        .map_err(|e| anyhow::anyhow!("构建去重目录树状态异常: {}", e))?;
        let pool = DedupePoolConfig {
            read_accts,
            read_pkey,
            read_strat,
            read_cd,
            write_accts,
            write_pkey,
            write_strat,
            write_cd,
            eff_conc: write_conc.max(1),
        };

        let ctx = DedupeRunCtx {
            drive,
            pool: &pool,
            control,
            job_id,
        };

        if opts.merge_duplicate_dirs {
            state = self.run_dedupe_merge_dirs(&ctx, state).await?;
        }

        let opts_bg = opts.clone();
        let plan_ctrl = control.map(|c| {
            let child = Arc::new(JobControl::new());
            c.link_child(&child);
            child
        });
        let (mut state, planned_file_ops) = tokio::task::spawn_blocking(move || {
            let ctrl_ref = plan_ctrl.as_deref();
            let (mut planned_file_ops, planned_removed_ids) =
                Self::plan_duplicate_file_ops(&opts_bg, ctrl_ref, &mut state);
            if opts_bg.clean_zero_byte_files && !Self::is_dedupe_cancelled(ctrl_ref) {
                Self::plan_standalone_zero_byte_ops(
                    &planned_removed_ids,
                    &mut planned_file_ops,
                    &mut state,
                );
            }
            (state, planned_file_ops)
        })
        .await
        .map_err(|e| anyhow::anyhow!("规划去重文件操作异常: {}", e))?;

        if !planned_file_ops.is_empty() && !Self::is_dedupe_cancelled(control) {
            self.execute_planned_file_ops(&ctx, planned_file_ops, &mut state)
                .await?;
        }

        if opts.clean_empty_dirs {
            state = self
                .run_dedupe_prune_empty_dirs(drive, &pool, control, state)
                .await?;
        }

        if Self::is_dedupe_cancelled(control) {
            state.push_action(
                "cancelled",
                drive.drive_name.clone(),
                String::new(),
                "整合任务已手动停止，已完成的操作已保留并同步刷新 Rclone".to_string(),
            );
        }

        let (mut state, remaining_duplicate_groups) = tokio::task::spawn_blocking(move || {
            let count = state.count_remaining_duplicate_groups();
            (state, count)
        })
        .await
        .map_err(|e| anyhow::anyhow!("统计剩余重复分组异常: {}", e))?;
        state.report.remaining_duplicate_groups = remaining_duplicate_groups;
        state.report.duration_ms = t0.elapsed().as_millis();
        Ok((state.report, state.rclone_hints))
    }

    fn execute_dedupe_dry_run(
        drive: &DriveRecord,
        nodes_vec: Vec<CloudNode>,
        opts: &DriveDedupeOptions,
        control: Option<&JobControl>,
    ) -> (DriveDedupeReport, Vec<RcloneRefreshHint>) {
        let mut state = DedupeGraphState::new(drive, nodes_vec, opts);

        if opts.merge_duplicate_dirs && !Self::is_dedupe_cancelled(control) {
            Self::run_dedupe_merge_dirs_dry_run(control, &mut state);
        }

        if !Self::is_dedupe_cancelled(control) {
            let (mut planned_file_ops, planned_removed_ids) =
                Self::plan_duplicate_file_ops(opts, control, &mut state);
            if opts.clean_zero_byte_files && !Self::is_dedupe_cancelled(control) {
                Self::plan_standalone_zero_byte_ops(
                    &planned_removed_ids,
                    &mut planned_file_ops,
                    &mut state,
                );
            }
            for op in planned_file_ops {
                if Self::is_dedupe_cancelled(control) {
                    break;
                }
                state.apply_file_op_success(op);
            }
        }

        if opts.clean_empty_dirs && !Self::is_dedupe_cancelled(control) {
            Self::run_dedupe_prune_empty_dirs_dry_run(control, &mut state);
        }

        if Self::is_dedupe_cancelled(control) {
            state.push_action(
                "cancelled",
                drive.drive_name.clone(),
                String::new(),
                "整合任务已手动停止，已完成的操作已保留并同步刷新 Rclone".to_string(),
            );
        }

        state.report.remaining_duplicate_groups = state.count_remaining_duplicate_groups();
        (state.report, state.rclone_hints)
    }

    fn run_dedupe_merge_dirs_dry_run(control: Option<&JobControl>, state: &mut DedupeGraphState) {
        let mut work = state.init_dir_merge_work();
        let mut passes = 0usize;
        while passes < 20_000 {
            if Self::is_dedupe_cancelled(control) {
                break;
            }
            let Some((_depth, ppath, name, pid)) = work.worklist.pop_first() else {
                break;
            };
            let mut ids: Vec<String> = match work.dir_groups.get(&(pid.clone(), name.clone())) {
                Some(set) if set.len() > 1 => set
                    .iter()
                    .filter(|id| {
                        !state.failed_dirs.contains(*id) && state.nodes_map.contains_key(*id)
                    })
                    .cloned()
                    .collect(),
                _ => continue,
            };
            if ids.len() <= 1 {
                continue;
            }
            passes += 1;

            let group_path = format!("{}/{}", ppath.trim_end_matches('/'), name);
            state.sort_dir_merge_candidates(&mut ids);

            let primary_id = ids[0].clone();
            let secondary_ids: Vec<String> = ids[1..].to_vec();
            let mut merged_any_secondary = false;
            let target = DirMergeTarget {
                pid: &pid,
                name: &name,
                group_path: &group_path,
                primary_id: &primary_id,
            };

            for sec_id in secondary_ids {
                if Self::is_dedupe_cancelled(control) {
                    break;
                }
                let sec_children: Vec<CloudNode> = state
                    .children_by_parent
                    .get(&sec_id)
                    .map(|cids| {
                        cids.iter()
                            .filter_map(|cid| state.nodes_map.get(cid).cloned())
                            .collect()
                    })
                    .unwrap_or_default();

                for child in sec_children {
                    let child_path = format!("{}/{}", target.group_path, child.name);
                    state.apply_moved_child(
                        MovedChild {
                            id: child.id,
                            name: child.name,
                            is_dir: child.is_dir,
                            path: child_path,
                        },
                        &sec_id,
                        target.primary_id,
                        &mut work,
                    );
                }

                state.finalize_merged_secondary_dir(&target, sec_id, &mut work);
                merged_any_secondary = true;
            }

            if merged_any_secondary {
                state.report.dirs_merged += 1;
                state.rclone_hints.push(RcloneRefreshHint {
                    path: group_path.clone(),
                    is_dir: true,
                    is_deleted: false,
                });
                state.push_action(
                    "merge_dir",
                    group_path,
                    primary_id,
                    "同名目录已整合为主目录".to_string(),
                );
            }
        }
    }

    fn run_dedupe_prune_empty_dirs_dry_run(
        control: Option<&JobControl>,
        state: &mut DedupeGraphState,
    ) {
        let mut empty_by_depth = state.init_empty_dirs_by_depth();
        for _pass in 0..20_000usize {
            if Self::is_dedupe_cancelled(control) {
                break;
            }
            let Some((_max_depth, layer_set)) = empty_by_depth.pop_last() else {
                break;
            };
            if layer_set.is_empty() {
                break;
            }
            for (dpath, did) in layer_set {
                if Self::is_dedupe_cancelled(control) {
                    break;
                }
                state.apply_pruned_empty_dir(did, dpath, &mut empty_by_depth);
            }
        }
    }

    fn is_dedupe_cancelled(control: Option<&JobControl>) -> bool {
        control.map(|c| c.is_cancelled()).unwrap_or(false)
    }

    async fn run_dedupe_merge_dirs(
        &self,
        ctx: &DedupeRunCtx<'_>,
        mut state: DedupeGraphState,
    ) -> Result<DedupeGraphState> {
        if Self::is_dedupe_cancelled(ctx.control) {
            return Ok(state);
        }
        let (mut state, mut work) = tokio::task::spawn_blocking(move || {
            let work = state.init_dir_merge_work();
            (state, work)
        })
        .await
        .map_err(|e| anyhow::anyhow!("扫描重复目录分组异常: {}", e))?;

        let mut passes = 0usize;
        while passes < 20_000 {
            let Some((_depth, ppath, name, pid)) = work.worklist.pop_first() else {
                break;
            };
            let mut ids: Vec<String> = match work.dir_groups.get(&(pid.clone(), name.clone())) {
                Some(set) if set.len() > 1 => set
                    .iter()
                    .filter(|id| {
                        !state.failed_dirs.contains(*id) && state.nodes_map.contains_key(*id)
                    })
                    .cloned()
                    .collect(),
                _ => continue,
            };
            if ids.len() <= 1 {
                continue;
            }
            passes += 1;

            if Self::is_dedupe_cancelled(ctx.control) {
                break;
            }
            if let Some(ctrl) = ctx.control {
                if ctrl.wait_if_paused_or_cancelled().await {
                    break;
                }
            }

            let group_path = format!("{}/{}", ppath.trim_end_matches('/'), name);
            state.sort_dir_merge_candidates(&mut ids);

            let primary_id = ids[0].clone();
            let secondary_ids: Vec<String> = ids[1..].to_vec();
            let mut merged_any_secondary = false;
            let target = DirMergeTarget {
                pid: &pid,
                name: &name,
                group_path: &group_path,
                primary_id: &primary_id,
            };

            for sec_id in secondary_ids {
                if self
                    .merge_single_secondary_dir(ctx, &target, sec_id, &mut work, &mut state)
                    .await?
                {
                    merged_any_secondary = true;
                }
            }

            if merged_any_secondary {
                state.report.dirs_merged += 1;
                state.rclone_hints.push(RcloneRefreshHint {
                    path: group_path.clone(),
                    is_dir: true,
                    is_deleted: false,
                });
                state.push_action(
                    "merge_dir",
                    group_path,
                    primary_id,
                    "同名目录已整合为主目录".to_string(),
                );
            }
        }
        Ok(state)
    }

    async fn merge_single_secondary_dir(
        &self,
        ctx: &DedupeRunCtx<'_>,
        target: &DirMergeTarget<'_>,
        sec_id: String,
        work: &mut DirMergeWork,
        state: &mut DedupeGraphState,
    ) -> Result<bool> {
        let sec_children: Vec<CloudNode> = state
            .children_by_parent
            .get(&sec_id)
            .map(|cids| {
                cids.iter()
                    .filter_map(|cid| state.nodes_map.get(cid).cloned())
                    .collect()
            })
            .unwrap_or_default();

        let all_moved_ok = if !sec_children.is_empty() {
            self.move_secondary_dir_children_live(ctx, target, &sec_id, sec_children, work, state)
                .await?
        } else {
            true
        };

        if !all_moved_ok {
            state.failed_dirs.insert(sec_id.clone());
            if let Some(g) = work
                .dir_groups
                .get_mut(&(target.pid.to_string(), target.name.to_string()))
            {
                g.remove(&sec_id);
            }
            return Ok(false);
        }

        if !self
            .verify_and_trash_secondary_dir(ctx.drive, ctx.pool, target.group_path, &sec_id, state)
            .await
        {
            state.failed_dirs.insert(sec_id.clone());
            if let Some(g) = work
                .dir_groups
                .get_mut(&(target.pid.to_string(), target.name.to_string()))
            {
                g.remove(&sec_id);
            }
            return Ok(false);
        }

        state.finalize_merged_secondary_dir(target, sec_id, work);
        Ok(true)
    }

    async fn move_secondary_dir_children_live(
        &self,
        ctx: &DedupeRunCtx<'_>,
        target: &DirMergeTarget<'_>,
        sec_id: &str,
        sec_children: Vec<CloudNode>,
        work: &mut DirMergeWork,
        state: &mut DedupeGraphState,
    ) -> Result<bool> {
        let mut all_moved_ok = true;
        let sem = Arc::new(Semaphore::new(ctx.pool.eff_conc.min(sec_children.len())));
        let mut join_set = JoinSet::new();
        let apply_result =
            |res: Result<(String, String, bool, String, Result<()>), tokio::task::JoinError>,
             state: &mut DedupeGraphState,
             work: &mut DirMergeWork,
             all_moved_ok: &mut bool| {
                let (cid, child_name, child_is_dir, child_path, res) = match res {
                    Ok(val) => val,
                    Err(join_err) => {
                        crate::metrics::record_join_error("dedupe_worker", join_err, Some(self));
                        *all_moved_ok = false;
                        return;
                    }
                };
                match res {
                    Ok(()) => {
                        state.apply_moved_child(
                            MovedChild {
                                id: cid,
                                name: child_name,
                                is_dir: child_is_dir,
                                path: child_path,
                            },
                            sec_id,
                            target.primary_id,
                            work,
                        );
                    }
                    Err(e) => {
                        *all_moved_ok = false;
                        state.report.errors.push(format!(
                            "移动子节点 '{}' ({}) 到主目录 {} 失败: {}",
                            child_path, cid, target.primary_id, e
                        ));
                    }
                }
            };

        for child in sec_children {
            while let Some(res) = join_set.try_join_next() {
                apply_result(res, state, work, &mut all_moved_ok);
            }
            let Some(permit) = acquire_permit_cancellable(&sem, ctx.control).await? else {
                all_moved_ok = false;
                break;
            };
            let hub = self.gdrive.clone();
            let w_accts = ctx.pool.write_accts.clone();
            let w_pk = ctx.pool.write_pkey.clone();
            let w_strat = ctx.pool.write_strat;
            let w_cd = ctx.pool.write_cd;
            let did = ctx.drive.drive_id.clone();
            let s_id = sec_id.to_string();
            let p_id = target.primary_id.to_string();
            let gp = target.group_path.to_string();
            let child_is_dir = child.is_dir;
            let child_name = child.name.clone();
            join_set.spawn(async move {
                let _permit = permit;
                let child_path = format!("{}/{}", gp, child_name);
                let res = hub
                    .pool()
                    .move_file_parent_pooled(
                        PoolCallCtx {
                            candidates: &w_accts,
                            pool_key: &w_pk,
                            strategy: w_strat,
                            cooldown_base_secs: w_cd,
                        },
                        &did,
                        &child.id,
                        &s_id,
                        &p_id,
                    )
                    .await;
                (child.id, child_name, child_is_dir, child_path, res)
            });
        }
        while let Some(res) = join_set.join_next().await {
            apply_result(res, state, work, &mut all_moved_ok);
        }
        Ok(all_moved_ok)
    }

    async fn verify_and_trash_secondary_dir(
        &self,
        drive: &DriveRecord,
        pool: &DedupePoolConfig,
        group_path: &str,
        sec_id: &str,
        state: &mut DedupeGraphState,
    ) -> bool {
        match self
            .gdrive
            .pool()
            .has_any_live_child_pooled(
                PoolCallCtx {
                    candidates: &pool.read_accts,
                    pool_key: &pool.read_pkey,
                    strategy: pool.read_strat,
                    cooldown_base_secs: pool.read_cd,
                },
                &drive.drive_id,
                drive.is_team_drive,
                sec_id,
            )
            .await
        {
            Ok(true) => {
                state.report.errors.push(format!(
                    "跳过回收重复目录 '{}' ({})：云端实查仍有未同步子项，请先增量同步后再重试",
                    group_path, sec_id
                ));
                return false;
            }
            Ok(false) => {}
            Err(e) => {
                state.report.errors.push(format!(
                    "校验重复目录 '{}' ({}) 云端内容失败: {}",
                    group_path, sec_id, e
                ));
                return false;
            }
        }

        if let Err(e) = self
            .gdrive
            .pool()
            .trash_file_pooled(
                &pool.write_accts,
                &pool.write_pkey,
                pool.write_strat,
                pool.write_cd,
                &drive.drive_id,
                sec_id,
            )
            .await
        {
            state.report.errors.push(format!(
                "回收已搬空的重复目录 '{}' ({}) 失败: {}",
                group_path, sec_id, e
            ));
            return false;
        }
        true
    }

    fn plan_duplicate_file_ops(
        opts: &DriveDedupeOptions,
        control: Option<&JobControl>,
        state: &mut DedupeGraphState,
    ) -> (Vec<PlannedFileOp>, HashSet<String>) {
        let mut file_groups: HashMap<(String, String), Vec<CloudNode>> = HashMap::new();
        for n in state.nodes_map.values() {
            if n.id == state.drive_id || n.is_dir {
                continue;
            }
            file_groups
                .entry((n.parent_id.clone(), n.name.clone()))
                .or_default()
                .push(n.clone());
        }

        let mut dup_file_groups: Vec<(String, String, String, Vec<CloudNode>)> = Vec::new();
        for ((pid, name), list) in file_groups {
            if list.len() <= 1 {
                continue;
            }
            let (ppath, _) = state.resolve_path(&pid);
            let fpath = format!("{}/{}", ppath.trim_end_matches('/'), name);
            if !state.in_scope(&fpath) {
                continue;
            }
            dup_file_groups.push((ppath, pid, name, list));
        }
        dup_file_groups.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));

        let mut acc = FilePlanAcc {
            sibling_names_cache: HashMap::new(),
            planned_file_ops: Vec::new(),
            planned_removed_ids: HashSet::new(),
        };

        for (ppath, pid, name, list) in dup_file_groups {
            if Self::is_dedupe_cancelled(control) {
                break;
            }
            let fpath = format!("{}/{}", ppath.trim_end_matches('/'), name);
            let (zero_files, mut normal_files): (Vec<CloudNode>, Vec<CloudNode>) =
                list.into_iter().partition(is_truly_zero_byte_file);

            if !zero_files.is_empty() {
                Self::plan_duplicate_zero_byte_files(
                    opts,
                    &ppath,
                    &fpath,
                    zero_files,
                    !normal_files.is_empty(),
                    &mut acc.planned_file_ops,
                    &mut acc.planned_removed_ids,
                );
                if normal_files.is_empty() {
                    continue;
                }
            }
            if normal_files.len() <= 1 {
                continue;
            }

            // Default sort largest first, then newest modified_time, then id
            normal_files.sort_by(|a, b| {
                b.size
                    .cmp(&a.size)
                    .then_with(|| b.modified_time.cmp(&a.modified_time))
                    .then_with(|| a.id.cmp(&b.id))
            });

            let first_size = normal_files[0].size;
            let same_size = normal_files.iter().all(|n| n.size == first_size);
            let first_md5 = normal_files
                .iter()
                .map(|n| n.md5_checksum.as_str())
                .find(|m| !m.is_empty())
                .unwrap_or("");
            let same_md5 = first_md5.is_empty()
                || normal_files
                    .iter()
                    .all(|n| n.md5_checksum.is_empty() || n.md5_checksum == first_md5);

            if same_size && same_md5 {
                if !opts.dedupe_identical_files {
                    continue;
                }
                let kept = &normal_files[0];
                for dup in &normal_files[1..] {
                    acc.planned_removed_ids.insert(dup.id.clone());
                    acc.planned_file_ops.push(PlannedFileOp::Trash {
                        node_id: dup.id.clone(),
                        fpath: fpath.clone(),
                        hint_path: ppath.clone(),
                        hint_is_dir: true,
                        hint_is_deleted: false,
                        action_kind: "trash_identical_file",
                        detail: format!(
                            "内容一致 ({})，保留 {}，副本移入回收站",
                            Self::format_human_bytes(kept.size),
                            kept.id
                        ),
                        err_prefix: "回收重复文件",
                        counter: FileOpCounter::Identical,
                    });
                }
            } else {
                let group = FilePlanGroup {
                    ppath: &ppath,
                    pid: &pid,
                    name: &name,
                    fpath: &fpath,
                };
                Self::plan_size_mismatch_group(opts, &group, &mut normal_files, &mut acc, state);
            }
        }
        (acc.planned_file_ops, acc.planned_removed_ids)
    }

    fn plan_duplicate_zero_byte_files(
        opts: &DriveDedupeOptions,
        ppath: &str,
        fpath: &str,
        zero_files: Vec<CloudNode>,
        has_normal_files: bool,
        planned_file_ops: &mut Vec<PlannedFileOp>,
        planned_removed_ids: &mut HashSet<String>,
    ) {
        if has_normal_files {
            for zf in zero_files {
                planned_removed_ids.insert(zf.id.clone());
                planned_file_ops.push(PlannedFileOp::Trash {
                    node_id: zf.id,
                    fpath: fpath.to_string(),
                    hint_path: fpath.to_string(),
                    hint_is_dir: false,
                    hint_is_deleted: true,
                    action_kind: "trash_zero_file",
                    detail: "同目录存在正常非空文件，0B 空文件移入回收站".to_string(),
                    err_prefix: "回收同名0B空文件",
                    counter: FileOpCounter::ZeroByte,
                });
            }
        } else if opts.clean_zero_byte_files {
            for zf in zero_files {
                planned_removed_ids.insert(zf.id.clone());
                planned_file_ops.push(PlannedFileOp::Trash {
                    node_id: zf.id,
                    fpath: fpath.to_string(),
                    hint_path: ppath.to_string(),
                    hint_is_dir: true,
                    hint_is_deleted: false,
                    action_kind: "trash_zero_file",
                    detail: "全组均为 0B 空文件，移入回收站".to_string(),
                    err_prefix: "回收0B空文件",
                    counter: FileOpCounter::ZeroByte,
                });
            }
        } else if opts.dedupe_identical_files {
            let mut zlist = zero_files;
            zlist.sort_by(|a, b| {
                b.modified_time
                    .cmp(&a.modified_time)
                    .then_with(|| a.id.cmp(&b.id))
            });
            let kept = &zlist[0];
            for dup in &zlist[1..] {
                planned_removed_ids.insert(dup.id.clone());
                planned_file_ops.push(PlannedFileOp::Trash {
                    node_id: dup.id.clone(),
                    fpath: fpath.to_string(),
                    hint_path: ppath.to_string(),
                    hint_is_dir: true,
                    hint_is_deleted: false,
                    action_kind: "trash_identical_file",
                    detail: format!("保留最新 {}，重复副本移入回收站", kept.id),
                    err_prefix: "回收重复文件",
                    counter: FileOpCounter::Identical,
                });
            }
        }
    }

    fn plan_size_mismatch_group(
        opts: &DriveDedupeOptions,
        group: &FilePlanGroup<'_>,
        normal_files: &mut [CloudNode],
        acc: &mut FilePlanAcc,
        state: &mut DedupeGraphState,
    ) {
        let effective_policy = match opts.size_mismatch_policy {
            SizeMismatchPolicy::SmartByType => {
                if Self::is_video_filename_for_dedupe(group.name) {
                    SizeMismatchPolicy::KeepLargest
                } else {
                    SizeMismatchPolicy::KeepNewestValid
                }
            }
            other => other,
        };

        match effective_policy {
            SizeMismatchPolicy::KeepNewestValid => {
                normal_files.sort_by(|a, b| {
                    b.modified_time
                        .cmp(&a.modified_time)
                        .then_with(|| b.size.cmp(&a.size))
                        .then_with(|| a.id.cmp(&b.id))
                });
                let kept = &normal_files[0];
                let policy_tag = if opts.size_mismatch_policy == SizeMismatchPolicy::SmartByType {
                    "智能策略(元数据留最新)"
                } else {
                    "保留最新且正常"
                };
                for dup in &normal_files[1..] {
                    acc.planned_removed_ids.insert(dup.id.clone());
                    acc.planned_file_ops.push(PlannedFileOp::Trash {
                        node_id: dup.id.clone(),
                        fpath: group.fpath.to_string(),
                        hint_path: group.ppath.to_string(),
                        hint_is_dir: true,
                        hint_is_deleted: false,
                        action_kind: "trash_older_file",
                        detail: format!(
                            "{}：保留最新 {} ({}, {})，旧份 ({}, {}) 移入回收站",
                            policy_tag,
                            kept.id,
                            Self::format_human_bytes(kept.size),
                            Self::format_unix_ts_short(kept.modified_time),
                            Self::format_human_bytes(dup.size),
                            Self::format_unix_ts_short(dup.modified_time)
                        ),
                        err_prefix: "回收较旧同名文件",
                        counter: FileOpCounter::MismatchTrash,
                    });
                }
            }
            SizeMismatchPolicy::KeepLargest | SizeMismatchPolicy::SmartByType => {
                let kept = &normal_files[0];
                let policy_tag = if opts.size_mismatch_policy == SizeMismatchPolicy::SmartByType {
                    "智能策略(视频留最大)"
                } else {
                    "大小不同"
                };
                for dup in &normal_files[1..] {
                    acc.planned_removed_ids.insert(dup.id.clone());
                    acc.planned_file_ops.push(PlannedFileOp::Trash {
                        node_id: dup.id.clone(),
                        fpath: group.fpath.to_string(),
                        hint_path: group.ppath.to_string(),
                        hint_is_dir: true,
                        hint_is_deleted: false,
                        action_kind: "trash_smaller_file",
                        detail: format!(
                            "{}：保留最大份 {} ({})，本份 ({}) 移入回收站",
                            policy_tag,
                            kept.id,
                            Self::format_human_bytes(kept.size),
                            Self::format_human_bytes(dup.size)
                        ),
                        err_prefix: "回收较小同名文件",
                        counter: FileOpCounter::MismatchTrash,
                    });
                }
            }
            SizeMismatchPolicy::RenameKeepAll => {
                let kept = &normal_files[0];
                let existing_sibling_names = acc
                    .sibling_names_cache
                    .entry(group.pid.to_string())
                    .or_insert_with(|| state.collect_sibling_names(group.pid));
                for dup in &normal_files[1..] {
                    let new_name = Self::make_conflict_rename(&dup.name, existing_sibling_names);
                    existing_sibling_names.insert(new_name.clone());
                    acc.planned_file_ops.push(PlannedFileOp::Rename {
                        node_id: dup.id.clone(),
                        fpath: group.fpath.to_string(),
                        ppath: group.ppath.to_string(),
                        new_name: new_name.clone(),
                        detail: format!(
                            "大小不同 ({} vs {})，安全改名为 '{}' 共存",
                            Self::format_human_bytes(dup.size),
                            Self::format_human_bytes(kept.size),
                            new_name
                        ),
                    });
                }
            }
            SizeMismatchPolicy::Skip => {
                let kept = &normal_files[0];
                state.report.mismatch_groups_skipped += 1;
                let sizes_desc = normal_files
                    .iter()
                    .map(|n| {
                        format!(
                            "{}({}, {})",
                            n.id,
                            Self::format_human_bytes(n.size),
                            Self::format_unix_ts_short(n.modified_time)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" / ");
                state.push_action(
                    "skip_mismatch",
                    group.fpath.to_string(),
                    kept.id.clone(),
                    format!("大小不同已跳过，留待人工核对：{}", sizes_desc),
                );
            }
        }
    }

    fn plan_standalone_zero_byte_ops(
        planned_removed_ids: &HashSet<String>,
        planned_file_ops: &mut Vec<PlannedFileOp>,
        state: &mut DedupeGraphState,
    ) {
        let mut zero_candidates: Vec<(String, String)> = Vec::new();
        let DedupeGraphState {
            drive_id,
            scope_prefix,
            scope_child_prefix,
            nodes_map,
            path_cache,
            ..
        } = state;
        for n in nodes_map.values() {
            if n.id == *drive_id
                || planned_removed_ids.contains(&n.id)
                || !is_truly_zero_byte_file(n)
            {
                continue;
            }
            let (fpath, _) = Self::resolve_node_path_with_dir_cache(nodes_map, path_cache, n);
            if !path_in_scope(scope_prefix, scope_child_prefix, &fpath) {
                continue;
            }
            zero_candidates.push((fpath, n.id.clone()));
        }
        zero_candidates.sort_by(|a, b| a.0.cmp(&b.0));

        for (fpath, zid) in zero_candidates {
            planned_file_ops.push(PlannedFileOp::Trash {
                node_id: zid,
                fpath: fpath.clone(),
                hint_path: fpath,
                hint_is_dir: false,
                hint_is_deleted: true,
                action_kind: "trash_zero_file",
                detail: "0 字节空文件移入回收站".to_string(),
                err_prefix: "回收独立0B空文件",
                counter: FileOpCounter::ZeroByte,
            });
        }
    }

    async fn execute_planned_file_ops(
        &self,
        ctx: &DedupeRunCtx<'_>,
        planned_file_ops: Vec<PlannedFileOp>,
        state: &mut DedupeGraphState,
    ) -> Result<()> {
        let total_ops = planned_file_ops.len();
        let batch_conc = ctx.pool.eff_conc.min(total_ops);
        let w_count = ctx.pool.write_accts.len();
        if let Some(jid) = ctx.job_id {
            self.update_job_progress(
                jid,
                format!(
                    "正在并发处理同名/空文件 0/{}（{} 并发 · {} 可写号）",
                    total_ops, batch_conc, w_count
                ),
                0,
                Some(total_ops),
            );
        }

        let sem = Arc::new(Semaphore::new(batch_conc));
        let done_cnt = Arc::new(AtomicUsize::new(0));
        let mut join_set = JoinSet::new();
        let apply_result = |res: Result<(PlannedFileOp, Result<()>), tokio::task::JoinError>,
                            state: &mut DedupeGraphState| {
            let (op, res) = match res {
                Ok(val) => val,
                Err(join_err) => {
                    crate::metrics::record_join_error("dedupe_worker", join_err, Some(self));
                    return;
                }
            };
            match res {
                Ok(()) => state.apply_file_op_success(op),
                Err(e) => Self::record_file_op_error(op, &e, state),
            }
        };

        for op in planned_file_ops {
            while let Some(res) = join_set.try_join_next() {
                apply_result(res, state);
            }
            let Some(permit) = acquire_permit_cancellable(&sem, ctx.control).await? else {
                break;
            };
            let hub = self.gdrive.clone();
            let w_accts = ctx.pool.write_accts.clone();
            let w_pk = ctx.pool.write_pkey.clone();
            let w_strat = ctx.pool.write_strat;
            let w_cd = ctx.pool.write_cd;
            let did = ctx.drive.drive_id.clone();
            let coord = self.clone();
            let jid_owned = ctx.job_id.map(|s| s.to_string());
            let dc = done_cnt.clone();

            join_set.spawn(async move {
                let _permit = permit;
                let res = match &op {
                    PlannedFileOp::Trash { node_id, .. } => {
                        hub.pool()
                            .trash_file_pooled(&w_accts, &w_pk, w_strat, w_cd, &did, node_id)
                            .await
                    }
                    PlannedFileOp::Rename {
                        node_id, new_name, ..
                    } => {
                        hub.pool()
                            .rename_file_pooled(
                                PoolCallCtx {
                                    candidates: &w_accts,
                                    pool_key: &w_pk,
                                    strategy: w_strat,
                                    cooldown_base_secs: w_cd,
                                },
                                &did,
                                node_id,
                                new_name,
                            )
                            .await
                    }
                };
                let done = dc.fetch_add(1, Ordering::Relaxed) + 1;
                if let Some(ref jid) = jid_owned {
                    if done.is_multiple_of(5) || done == total_ops {
                        let msg = format!(
                            "正在并发处理同名/空文件 {}/{}（{} 并发 · {} 可写号）",
                            done, total_ops, batch_conc, w_count
                        );
                        coord.update_job_progress(jid, msg, done, Some(total_ops));
                    }
                }
                (op, res)
            });
        }

        while let Some(res) = join_set.join_next().await {
            apply_result(res, state);
        }
        Ok(())
    }

    fn record_file_op_error(op: PlannedFileOp, err: &anyhow::Error, state: &mut DedupeGraphState) {
        match op {
            PlannedFileOp::Trash {
                node_id,
                fpath,
                err_prefix,
                ..
            } => {
                state.report.errors.push(format!(
                    "{} '{}' ({}) 失败: {}",
                    err_prefix, fpath, node_id, err
                ));
            }
            PlannedFileOp::Rename {
                node_id,
                fpath,
                new_name,
                ..
            } => {
                state.report.errors.push(format!(
                    "重命名冲突文件 '{}' ({}) 为 '{}' 失败: {}",
                    fpath, node_id, new_name, err
                ));
            }
        }
    }

    async fn run_dedupe_prune_empty_dirs(
        &self,
        drive: &DriveRecord,
        pool: &DedupePoolConfig,
        control: Option<&JobControl>,
        mut state: DedupeGraphState,
    ) -> Result<DedupeGraphState> {
        if Self::is_dedupe_cancelled(control) {
            return Ok(state);
        }
        let (mut state, mut empty_by_depth) = tokio::task::spawn_blocking(move || {
            let empty_by_depth = state.init_empty_dirs_by_depth();
            (state, empty_by_depth)
        })
        .await
        .map_err(|e| anyhow::anyhow!("扫描空目录列表异常: {}", e))?;

        for _pass in 0..20_000usize {
            if Self::is_dedupe_cancelled(control) {
                break;
            }
            let Some((_max_depth, layer_set)) = empty_by_depth.pop_last() else {
                break;
            };
            let layer: Vec<(String, String)> = layer_set.into_iter().collect();

            let progressed = self
                .prune_empty_dir_layer_live(
                    drive,
                    pool,
                    control,
                    layer,
                    &mut empty_by_depth,
                    &mut state,
                )
                .await?;
            if !progressed {
                break;
            }
        }
        Ok(state)
    }

    async fn prune_empty_dir_layer_live(
        &self,
        drive: &DriveRecord,
        pool: &DedupePoolConfig,
        control: Option<&JobControl>,
        layer: Vec<(String, String)>,
        empty_by_depth: &mut BTreeMap<usize, BTreeSet<(String, String)>>,
        state: &mut DedupeGraphState,
    ) -> Result<bool> {
        let mut progressed = false;
        let sem = Arc::new(Semaphore::new(pool.eff_conc.min(layer.len())));
        let mut join_set = JoinSet::new();
        let apply_result =
            |res: Result<(String, String, Result<(), String>), tokio::task::JoinError>,
             state: &mut DedupeGraphState,
             empty_by_depth: &mut BTreeMap<usize, BTreeSet<(String, String)>>,
             progressed: &mut bool| {
                let (did, dpath, res) = match res {
                    Ok(val) => val,
                    Err(join_err) => {
                        crate::metrics::record_join_error("dedupe_worker", join_err, Some(self));
                        return;
                    }
                };
                match res {
                    Ok(()) => {
                        state.apply_pruned_empty_dir(did, dpath, empty_by_depth);
                        *progressed = true;
                    }
                    Err(reason) => {
                        state.failed_dirs.insert(did.clone());
                        state
                            .report
                            .errors
                            .push(format!("跳过回收空目录 '{}' ({})：{}", dpath, did, reason));
                    }
                }
            };

        for (dpath, did) in layer {
            while let Some(res) = join_set.try_join_next() {
                apply_result(res, state, empty_by_depth, &mut progressed);
            }
            let Some(permit) = acquire_permit_cancellable(&sem, control).await? else {
                break;
            };
            let hub = self.gdrive.clone();
            let r_accts = pool.read_accts.clone();
            let r_pk = pool.read_pkey.clone();
            let r_strat = pool.read_strat;
            let r_cd = pool.read_cd;
            let w_accts = pool.write_accts.clone();
            let w_pk = pool.write_pkey.clone();
            let w_strat = pool.write_strat;
            let w_cd = pool.write_cd;
            let drv_id = drive.drive_id.clone();
            let is_td = drive.is_team_drive;
            join_set.spawn(async move {
                let _permit = permit;
                let res = match hub
                    .pool()
                    .has_any_live_child_pooled(
                        PoolCallCtx {
                            candidates: &r_accts,
                            pool_key: &r_pk,
                            strategy: r_strat,
                            cooldown_base_secs: r_cd,
                        },
                        &drv_id,
                        is_td,
                        &did,
                    )
                    .await
                {
                    Ok(true) => Err("云端实查存在未同步子项".to_string()),
                    Ok(false) => hub
                        .pool()
                        .trash_file_pooled(&w_accts, &w_pk, w_strat, w_cd, &drv_id, &did)
                        .await
                        .map_err(|e| format!("回收失败: {}", e)),
                    Err(e) => Err(format!("校验云端内容失败: {}", e)),
                };
                (did, dpath, res)
            });
        }
        while let Some(res) = join_set.join_next().await {
            apply_result(res, state, empty_by_depth, &mut progressed);
        }
        Ok(progressed)
    }
}
