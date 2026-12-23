use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(in crate::engine::dedupe) enum FileOpCounter {
    ZeroByte,
    Identical,
    MismatchTrash,
}

pub(in crate::engine::dedupe) enum PlannedFileOp {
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

pub(in crate::engine::dedupe) struct DedupeRunCtx<'a> {
    pub(in crate::engine::dedupe) drive: &'a DriveRecord,
    pub(in crate::engine::dedupe) pool: &'a DedupePoolConfig,
    pub(in crate::engine::dedupe) control: Option<&'a JobControl>,
    pub(in crate::engine::dedupe) job_id: Option<&'a str>,
}

pub(in crate::engine::dedupe) struct MovedChild {
    pub(in crate::engine::dedupe) id: String,
    pub(in crate::engine::dedupe) name: String,
    pub(in crate::engine::dedupe) is_dir: bool,
    pub(in crate::engine::dedupe) path: String,
}

pub(in crate::engine::dedupe) struct DirMergeTarget<'a> {
    pub(in crate::engine::dedupe) pid: &'a str,
    pub(in crate::engine::dedupe) name: &'a str,
    pub(in crate::engine::dedupe) group_path: &'a str,
    pub(in crate::engine::dedupe) primary_id: &'a str,
}

pub(in crate::engine::dedupe) struct DirMergeWork {
    pub(in crate::engine::dedupe) dir_groups: HashMap<(String, String), HashSet<String>>,
    pub(in crate::engine::dedupe) worklist: BTreeSet<(usize, String, String, String)>,
}

pub(in crate::engine::dedupe) struct FilePlanGroup<'a> {
    pub(in crate::engine::dedupe) ppath: &'a str,
    pub(in crate::engine::dedupe) pid: &'a str,
    pub(in crate::engine::dedupe) name: &'a str,
    pub(in crate::engine::dedupe) fpath: &'a str,
}

pub(in crate::engine::dedupe) struct FilePlanAcc {
    pub(in crate::engine::dedupe) sibling_names_cache: HashMap<String, HashSet<String>>,
    pub(in crate::engine::dedupe) planned_file_ops: Vec<PlannedFileOp>,
    pub(in crate::engine::dedupe) planned_removed_ids: HashSet<String>,
}

pub(in crate::engine::dedupe) fn path_in_scope(
    scope_prefix: &str,
    scope_child_prefix: &str,
    path: &str,
) -> bool {
    path == scope_prefix || path.starts_with(scope_child_prefix)
}

pub(in crate::engine::dedupe) fn is_dedupe_cancelled(control: Option<&JobControl>) -> bool {
    control.is_some_and(|c| c.is_cancelled())
}

pub(in crate::engine::dedupe) struct DedupeGraphState {
    pub(in crate::engine::dedupe) drive_id: String,
    pub(in crate::engine::dedupe) scope_prefix: String,
    pub(in crate::engine::dedupe) scope_child_prefix: String,
    pub(in crate::engine::dedupe) nodes_map: HashMap<String, CloudNode>,
    pub(in crate::engine::dedupe) children_by_parent: HashMap<String, HashSet<String>>,
    pub(in crate::engine::dedupe) path_cache: HashMap<String, (String, usize)>,
    pub(in crate::engine::dedupe) failed_dirs: HashSet<String>,
    pub(in crate::engine::dedupe) report: DriveDedupeReport,
    pub(in crate::engine::dedupe) rclone_hints: Vec<RcloneRefreshHint>,
}

impl DedupeGraphState {
    pub(in crate::engine::dedupe) fn in_scope(&self, path: &str) -> bool {
        path_in_scope(&self.scope_prefix, &self.scope_child_prefix, path)
    }

    pub(in crate::engine::dedupe) fn strictly_under_scope(&self, path: &str) -> bool {
        path.starts_with(&self.scope_child_prefix)
    }

    pub(in crate::engine::dedupe) fn resolve_path(&mut self, node_id: &str) -> (String, usize) {
        SyncCoordinator::resolve_path_cached(&self.nodes_map, &mut self.path_cache, node_id)
    }
}
