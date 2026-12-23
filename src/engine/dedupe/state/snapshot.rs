use super::model::{DedupeGraphState, DirMergeWork};
use crate::engine::SyncCoordinator;
use crate::models::{CloudNode, DriveDedupeOptions, DriveDedupeReport, DriveRecord};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

impl DedupeGraphState {
    pub(in crate::engine::dedupe) fn new(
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

    pub(in crate::engine::dedupe) fn init_dir_merge_work(&mut self) -> DirMergeWork {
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

    pub(in crate::engine::dedupe) fn init_empty_dirs_by_depth(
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

    pub(in crate::engine::dedupe) fn sort_dir_merge_candidates(&self, ids: &mut [String]) {
        ids.sort_by(|a, b| {
            let ca = self.children_by_parent.get(a).map_or(0, HashSet::len);
            let cb = self.children_by_parent.get(b).map_or(0, HashSet::len);
            let ma = self.nodes_map.get(a).map(|n| n.modified_time).unwrap_or(0);
            let mb = self.nodes_map.get(b).map(|n| n.modified_time).unwrap_or(0);
            cb.cmp(&ca).then_with(|| mb.cmp(&ma)).then_with(|| a.cmp(b))
        });
    }

    pub(in crate::engine::dedupe) fn collect_sibling_names(&self, pid: &str) -> HashSet<String> {
        let Some(cids) = self.children_by_parent.get(pid) else {
            return HashSet::new();
        };
        cids.iter()
            .filter_map(|cid| self.nodes_map.get(cid).map(|n| n.name.clone()))
            .collect()
    }
}
