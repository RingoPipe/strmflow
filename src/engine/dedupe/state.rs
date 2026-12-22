use super::super::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

const MAX_REPORT_ACTIONS: usize = 300;

#[derive(Clone, Copy)]
pub(super) enum FileOpCounter {
    ZeroByte,
    Identical,
    MismatchTrash,
}

pub(super) enum PlannedFileOp {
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

pub(in crate::engine) struct DedupePoolConfig {
    pub(in crate::engine) read_accts: Arc<Vec<GoogleAccount>>,
    pub(in crate::engine) read_pkey: String,
    pub(in crate::engine) read_strat: PoolScheduleStrategy,
    pub(in crate::engine) read_cd: u64,
    pub(in crate::engine) write_accts: Arc<Vec<GoogleAccount>>,
    pub(in crate::engine) write_pkey: String,
    pub(in crate::engine) write_strat: PoolScheduleStrategy,
    pub(in crate::engine) write_cd: u64,
    pub(in crate::engine) eff_conc: usize,
}

pub(in crate::engine) struct DedupeExecutionContext<'a> {
    pub(in crate::engine) drive: &'a DriveRecord,
    pub(in crate::engine) pool: DedupePoolConfig,
    pub(in crate::engine) nodes_vec: Vec<CloudNode>,
    pub(in crate::engine) opts: &'a DriveDedupeOptions,
    pub(in crate::engine) control: Option<&'a JobControl>,
    pub(in crate::engine) job_id: Option<&'a str>,
}

pub(super) struct DedupeRunCtx<'a> {
    pub(super) drive: &'a DriveRecord,
    pub(super) pool: &'a DedupePoolConfig,
    pub(super) control: Option<&'a JobControl>,
    pub(super) job_id: Option<&'a str>,
}

pub(super) struct MovedChild {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) is_dir: bool,
    pub(super) path: String,
}

pub(super) struct DirMergeTarget<'a> {
    pub(super) pid: &'a str,
    pub(super) name: &'a str,
    pub(super) group_path: &'a str,
    pub(super) primary_id: &'a str,
}

pub(super) struct DirMergeWork {
    pub(super) dir_groups: HashMap<(String, String), HashSet<String>>,
    pub(super) worklist: BTreeSet<(usize, String, String, String)>,
}

pub(super) struct FilePlanGroup<'a> {
    pub(super) ppath: &'a str,
    pub(super) pid: &'a str,
    pub(super) name: &'a str,
    pub(super) fpath: &'a str,
}

pub(super) struct FilePlanAcc {
    pub(super) sibling_names_cache: HashMap<String, HashSet<String>>,
    pub(super) planned_file_ops: Vec<PlannedFileOp>,
    pub(super) planned_removed_ids: HashSet<String>,
}

pub(super) fn path_in_scope(scope_prefix: &str, scope_child_prefix: &str, path: &str) -> bool {
    path == scope_prefix || path.starts_with(scope_child_prefix)
}

pub(super) fn is_dedupe_cancelled(control: Option<&JobControl>) -> bool {
    control.is_some_and(|c| c.is_cancelled())
}

pub(super) struct DedupeGraphState {
    pub(super) drive_id: String,
    pub(super) scope_prefix: String,
    pub(super) scope_child_prefix: String,
    pub(super) nodes_map: HashMap<String, CloudNode>,
    pub(super) children_by_parent: HashMap<String, HashSet<String>>,
    pub(super) path_cache: HashMap<String, (String, usize)>,
    pub(super) failed_dirs: HashSet<String>,
    pub(super) report: DriveDedupeReport,
    pub(super) rclone_hints: Vec<RcloneRefreshHint>,
}

impl DedupeGraphState {
    pub(super) fn new(
        drive: &DriveRecord,
        nodes_vec: Vec<CloudNode>,
        opts: &DriveDedupeOptions,
    ) -> Self {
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

    pub(super) fn in_scope(&self, path: &str) -> bool {
        path_in_scope(&self.scope_prefix, &self.scope_child_prefix, path)
    }

    pub(super) fn strictly_under_scope(&self, path: &str) -> bool {
        path.starts_with(&self.scope_child_prefix)
    }

    pub(super) fn push_action(
        &mut self,
        kind: &str,
        path: String,
        node_id: String,
        detail: String,
    ) {
        if self.report.actions.len() < MAX_REPORT_ACTIONS {
            self.report.actions.push(DedupeActionItem {
                kind: kind.to_string(),
                path,
                node_id,
                detail,
            });
        }
    }

    pub(super) fn resolve_path(&mut self, node_id: &str) -> (String, usize) {
        SyncCoordinator::resolve_path_cached(&self.nodes_map, &mut self.path_cache, node_id)
    }

    pub(super) fn init_dir_merge_work(&mut self) -> DirMergeWork {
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

    pub(super) fn init_empty_dirs_by_depth(
        &mut self,
    ) -> BTreeMap<usize, BTreeSet<(String, String)>> {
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

    pub(super) fn sort_dir_merge_candidates(&self, ids: &mut [String]) {
        ids.sort_by(|a, b| {
            let ca = self.children_by_parent.get(a).map_or(0, HashSet::len);
            let cb = self.children_by_parent.get(b).map_or(0, HashSet::len);
            let ma = self.nodes_map.get(a).map(|n| n.modified_time).unwrap_or(0);
            let mb = self.nodes_map.get(b).map(|n| n.modified_time).unwrap_or(0);
            cb.cmp(&ca).then_with(|| mb.cmp(&ma)).then_with(|| a.cmp(b))
        });
    }

    pub(super) fn finalize_merged_secondary_dir(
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

    /// Shared in-memory graph update for a moved child during directory merge.
    pub(super) fn apply_moved_child(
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

    /// Shared in-memory graph update for a trashed or renamed file.
    pub(super) fn apply_file_op_success(&mut self, op: PlannedFileOp) {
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

    /// Shared in-memory graph update for a pruned empty directory.
    pub(super) fn apply_pruned_empty_dir(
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

    pub(super) fn collect_sibling_names(&self, pid: &str) -> HashSet<String> {
        let Some(cids) = self.children_by_parent.get(pid) else {
            return HashSet::new();
        };
        cids.iter()
            .filter_map(|cid| self.nodes_map.get(cid).map(|n| n.name.clone()))
            .collect()
    }

    pub(super) fn count_remaining_duplicate_groups(&mut self) -> usize {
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
