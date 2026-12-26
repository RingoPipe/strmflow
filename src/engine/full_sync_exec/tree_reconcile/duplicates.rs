use super::super::state::{FullTreeReconcileOutcome, SubtreeDuplicateIndex, TreeReconcileCtx};
use crate::db::Database;
use crate::models::{CloudNode, DuplicateStrmConflict, DuplicateStrmPolicy};
use std::collections::HashMap;
use std::path::Path;

pub(super) fn build_subtree_duplicate_index(
    subtree_items: &[(CloudNode, String)],
) -> SubtreeDuplicateIndex {
    enum GroupSlot {
        Single(String, String),
        Multi(Vec<(String, String)>),
    }
    fn insert_slot(
        map: &mut HashMap<(String, String), GroupSlot>,
        key: (String, String),
        id: String,
        rp: String,
    ) {
        match map.entry(key) {
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(GroupSlot::Single(id, rp));
            }
            std::collections::hash_map::Entry::Occupied(mut o) => match o.get_mut() {
                GroupSlot::Multi(vec) => vec.push((id, rp)),
                GroupSlot::Single(prev_id, prev_rp) => {
                    let first = (std::mem::take(prev_id), std::mem::take(prev_rp));
                    *o.get_mut() = GroupSlot::Multi(vec![first, (id, rp)]);
                }
            },
        }
    }
    let mut parent_of: HashMap<String, String> = HashMap::with_capacity(subtree_items.len());
    let mut dir_groups: HashMap<(String, String), GroupSlot> = HashMap::new();
    let mut file_groups: HashMap<(String, String), GroupSlot> = HashMap::new();
    for (n, rp) in subtree_items {
        parent_of.insert(n.id.clone(), n.parent_id.clone());
        let key = (
            n.parent_id.clone(),
            Database::sanitize_drive_segment(&n.name),
        );
        if n.is_dir {
            insert_slot(&mut dir_groups, key, n.id.clone(), rp.clone());
        } else {
            insert_slot(&mut file_groups, key, n.id.clone(), rp.clone());
        }
    }
    let mut dup_dir_by_id: HashMap<String, (String, usize)> = HashMap::new();
    for slot in dir_groups.into_values() {
        if let GroupSlot::Multi(entries) = slot {
            let cnt = entries.len();
            for (id, rp) in entries {
                dup_dir_by_id.insert(id, (rp, cnt));
            }
        }
    }
    let mut dup_file_by_id: HashMap<String, (String, usize)> = HashMap::new();
    for slot in file_groups.into_values() {
        if let GroupSlot::Multi(entries) = slot {
            let cnt = entries.len();
            for (id, rp) in entries {
                dup_file_by_id.insert(id, (rp, cnt));
            }
        }
    }
    SubtreeDuplicateIndex {
        parent_of,
        dup_dir_by_id,
        dup_file_by_id,
    }
}

pub(super) fn should_skip_duplicate_conflict(
    ctx: &TreeReconcileCtx,
    node: &CloudNode,
    rel_path: &str,
    sp: &Path,
    dup_index: &SubtreeDuplicateIndex,
    out: &mut FullTreeReconcileOutcome,
) -> bool {
    let mut dup_reason: Option<(&'static str, String, usize)> = None;
    let mut cur_parent = node.parent_id.as_str();
    let mut hop_guard = 0usize;
    while !cur_parent.is_empty() && cur_parent != ctx.root_folder_id && hop_guard < 64 {
        hop_guard += 1;
        if let Some((dir_rel, cnt)) = dup_index.dup_dir_by_id.get(cur_parent) {
            dup_reason = Some(("duplicate_dir", dir_rel.clone(), *cnt));
        }
        match dup_index.parent_of.get(cur_parent) {
            Some(next_p) => cur_parent = next_p.as_str(),
            None => break,
        }
    }
    if dup_reason.is_none() {
        if let Some((file_rel, cnt)) = dup_index.dup_file_by_id.get(&node.id) {
            dup_reason = Some(("duplicate_file", file_rel.clone(), *cnt));
        }
    }
    let Some((kind, target, count)) = dup_reason else {
        return false;
    };
    if sp.exists() {
        return false;
    }
    let skipped = ctx.duplicate_policy == DuplicateStrmPolicy::Skip;
    if out.duplicate_conflicts.len() < ctx.conflict_room {
        out.duplicate_conflicts.push(DuplicateStrmConflict {
            rel_path: rel_path.to_string(),
            conflict_kind: kind.to_string(),
            conflict_target: target,
            duplicate_count: count,
            skipped,
        });
    }
    if skipped && out.sample_actions.len() < ctx.sample_room {
        out.sample_actions
            .push(format!("[跳过重名冲突] {rel_path}"));
    }
    skipped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::engine::full_sync_exec::state::FullSyncRules;
    use crate::engine::SyncCoordinator;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use crate::job_control::JobControl;
    use crate::metadata_transfer::UploadPreloadBudget;
    use crate::models::SyncTask;
    use crate::path_utils::PathLookupSet;
    use std::collections::HashSet;
    use std::path::PathBuf;
    use std::sync::Arc;

    fn node(id: &str, parent_id: &str, name: &str, is_dir: bool) -> CloudNode {
        CloudNode {
            id: id.to_string(),
            drive_id: "d1".to_string(),
            parent_id: parent_id.to_string(),
            name: name.to_string(),
            mime_type: String::new(),
            is_dir,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 0,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }
    }

    fn empty_outcome() -> FullTreeReconcileOutcome {
        FullTreeReconcileOutcome {
            was_cancelled: false,
            strm_created: 0,
            strm_updated: 0,
            meta_downloaded: 0,
            meta_uploaded: 0,
            meta_oversize_skipped: 0,
            duplicate_conflicts_skipped: 0,
            duplicate_conflicts: Vec::new(),
            oversized_meta_items: Vec::new(),
            sample_actions: Vec::new(),
            errors: Vec::new(),
            downstream_events: Vec::new(),
            expected_strm_paths: PathLookupSet::new(),
            expected_meta_paths: PathLookupSet::new(),
            pending_meta_dls: Vec::new(),
            pending_oversized_meta: Vec::new(),
            pending_meta_ups: Vec::new(),
            upload_preload_budget: UploadPreloadBudget::default_caps(),
        }
    }

    fn make_ctx(
        db_path: &Path,
        policy: DuplicateStrmPolicy,
        conflict_room: usize,
        sample_room: usize,
    ) -> TreeReconcileCtx {
        let db = Database::open(db_path).unwrap();
        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 5.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        TreeReconcileCtx {
            coord,
            ctrl: Arc::new(JobControl::new()),
            job_id: "j1".to_string(),
            scoped_task: SyncTask::default(),
            m_strm_root: PathBuf::from("/strm"),
            monitor_prefix: "/Drive".to_string(),
            root_folder_id: "root".to_string(),
            rules: FullSyncRules {
                strm_exts: HashSet::new(),
                meta_exts: HashSet::new(),
                upload_exts: HashSet::new(),
                exclude_kws: Vec::new(),
                min_bytes: 0,
                max_meta_bytes: None,
            },
            dry_run: false,
            duplicate_policy: policy,
            base_strm_created: 0,
            sample_room,
            conflict_room,
        }
    }

    #[test]
    fn build_subtree_duplicate_index_separates_dirs_and_files_and_detects_collisions() {
        let items = vec![
            (node("d1", "root", "DupDir", true), "DupDir".to_string()),
            (node("d2", "root", "DupDir", true), "DupDir".to_string()),
            (
                node("f_same", "root", "DupDir", false),
                "DupDir".to_string(),
            ),
            (
                node("f1", "root", "movie.mkv", false),
                "movie.mkv".to_string(),
            ),
            (
                node("f2", "root", "movie.mkv", false),
                "movie.mkv".to_string(),
            ),
            (
                node("f3", "root", "unique.mkv", false),
                "unique.mkv".to_string(),
            ),
        ];

        let idx = build_subtree_duplicate_index(&items);
        assert_eq!(
            idx.dup_dir_by_id.get("d1"),
            Some(&("DupDir".to_string(), 2))
        );
        assert_eq!(
            idx.dup_dir_by_id.get("d2"),
            Some(&("DupDir".to_string(), 2))
        );
        assert!(!idx.dup_file_by_id.contains_key("f_same"));
        assert_eq!(
            idx.dup_file_by_id.get("f1"),
            Some(&("movie.mkv".to_string(), 2))
        );
        assert_eq!(
            idx.dup_file_by_id.get("f2"),
            Some(&("movie.mkv".to_string(), 2))
        );
        assert!(!idx.dup_file_by_id.contains_key("f3"));
    }

    #[test]
    fn should_skip_duplicate_conflict_honors_policy_existing_strm_ancestor_and_caps() {
        let tmp = tempfile::tempdir().unwrap();
        let missing_sp = tmp.path().join("missing.strm");
        let existing_sp = tmp.path().join("existing.strm");
        std::fs::write(&existing_sp, b"url").unwrap();

        let dir1 = node("d1", "root", "Season 1", true);
        let dir2 = node("d2", "root", "Season 1", true);
        let child = node("c1", "d1", "ep1.mkv", false);
        let child2 = node("c2", "d1", "ep2.mkv", false);
        let items = vec![
            (dir1, "Season 1".to_string()),
            (dir2, "Season 1".to_string()),
            (child.clone(), "Season 1/ep1.mkv".to_string()),
            (child2.clone(), "Season 1/ep2.mkv".to_string()),
        ];
        let mut idx = build_subtree_duplicate_index(&items);

        let skip_ctx = make_ctx(
            &tmp.path().join("dup_skip.db"),
            DuplicateStrmPolicy::Skip,
            1,
            1,
        );
        let mut out = empty_outcome();
        assert!(should_skip_duplicate_conflict(
            &skip_ctx,
            &child,
            "Season 1/ep1.mkv",
            &missing_sp,
            &idx,
            &mut out,
        ));
        assert_eq!(out.duplicate_conflicts.len(), 1);
        assert_eq!(out.duplicate_conflicts[0].conflict_kind, "duplicate_dir");
        assert!(out.duplicate_conflicts[0].skipped);
        assert_eq!(out.sample_actions.len(), 1);

        // Second distinct duplicate conflict still skips, while conflict_room = 1 and sample_room = 1 cap recording.
        assert!(should_skip_duplicate_conflict(
            &skip_ctx,
            &child2,
            "Season 1/ep2.mkv",
            &missing_sp,
            &idx,
            &mut out,
        ));
        assert_eq!(out.duplicate_conflicts.len(), 1);
        assert_eq!(out.sample_actions.len(), 1);

        // Existing `.strm` on disk bypasses duplicate skip.
        assert!(!should_skip_duplicate_conflict(
            &skip_ctx,
            &child,
            "Season 1/ep1.mkv",
            &existing_sp,
            &idx,
            &mut out,
        ));

        // ForceGenerate policy records conflict (when room allows) without skipping.
        let force_ctx = make_ctx(
            &tmp.path().join("dup_force.db"),
            DuplicateStrmPolicy::ForceGenerate,
            5,
            5,
        );
        let mut out_ow = empty_outcome();
        assert!(!should_skip_duplicate_conflict(
            &force_ctx,
            &child,
            "Season 1/ep1.mkv",
            &missing_sp,
            &idx,
            &mut out_ow,
        ));
        assert_eq!(out_ow.duplicate_conflicts.len(), 1);
        assert!(!out_ow.duplicate_conflicts[0].skipped);
        assert!(out_ow.sample_actions.is_empty());

        // Cyclic parent_of graph terminates safely via hop_guard.
        idx.parent_of
            .insert("cyc_a".to_string(), "cyc_b".to_string());
        idx.parent_of
            .insert("cyc_b".to_string(), "cyc_a".to_string());
        let cyc_child = node("cyc_leaf", "cyc_a", "leaf.mkv", false);
        assert!(!should_skip_duplicate_conflict(
            &skip_ctx,
            &cyc_child,
            "leaf.mkv",
            &missing_sp,
            &idx,
            &mut out_ow,
        ));
    }
}
