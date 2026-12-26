use super::super::state::{path_in_scope, DedupeGraphState, FileOpCounter, PlannedFileOp};
use crate::engine::SyncCoordinator;
use crate::models::{is_truly_zero_byte_file, CloudNode, DriveDedupeOptions};
use std::collections::HashSet;

pub(super) fn plan_duplicate_zero_byte_files(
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

pub(in super::super) fn plan_standalone_zero_byte_ops(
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
        if n.id == *drive_id || planned_removed_ids.contains(&n.id) || !is_truly_zero_byte_file(n) {
            continue;
        }
        let (fpath, _) =
            SyncCoordinator::resolve_node_path_with_dir_cache(nodes_map, path_cache, n);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn zero_file(id: &str, modified_time: i64) -> CloudNode {
        CloudNode {
            id: id.to_string(),
            drive_id: "drv1".to_string(),
            parent_id: "p1".to_string(),
            name: "empty.mkv".to_string(),
            mime_type: "video/x-matroska".to_string(),
            is_dir: false,
            size: 0,
            md5_checksum: String::new(),
            modified_time,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }
    }

    #[test]
    fn plan_duplicate_zero_byte_files_covers_all_policy_branches() {
        let zeros = vec![zero_file("z_old", 10), zero_file("z_new", 20)];

        // When normal files coexist, all zero-byte copies are trashed regardless of clean_zero_byte_files
        let opts_off = DriveDedupeOptions {
            clean_zero_byte_files: false,
            dedupe_identical_files: false,
            ..Default::default()
        };
        let mut ops = Vec::new();
        let mut removed = HashSet::new();
        plan_duplicate_zero_byte_files(
            &opts_off,
            "/Media/Sub",
            "/Media/Sub/empty.mkv",
            zeros.clone(),
            true,
            &mut ops,
            &mut removed,
        );
        assert_eq!(ops.len(), 2);
        assert!(removed.contains("z_old") && removed.contains("z_new"));

        // All-zero group with clean_zero_byte_files=true trashes all copies
        let opts_clean = DriveDedupeOptions {
            clean_zero_byte_files: true,
            dedupe_identical_files: false,
            ..Default::default()
        };
        ops.clear();
        removed.clear();
        plan_duplicate_zero_byte_files(
            &opts_clean,
            "/Media/Sub",
            "/Media/Sub/empty.mkv",
            zeros.clone(),
            false,
            &mut ops,
            &mut removed,
        );
        assert_eq!(ops.len(), 2);

        // All-zero group with clean_zero_byte_files=false & dedupe_identical_files=true keeps newest
        let opts_dedupe = DriveDedupeOptions {
            clean_zero_byte_files: false,
            dedupe_identical_files: true,
            ..Default::default()
        };
        ops.clear();
        removed.clear();
        plan_duplicate_zero_byte_files(
            &opts_dedupe,
            "/Media/Sub",
            "/Media/Sub/empty.mkv",
            zeros.clone(),
            false,
            &mut ops,
            &mut removed,
        );
        assert_eq!(ops.len(), 1);
        assert!(removed.contains("z_old"));
        assert!(!removed.contains("z_new"));

        // All-zero group with both options disabled plans no ops
        ops.clear();
        removed.clear();
        plan_duplicate_zero_byte_files(
            &opts_off,
            "/Media/Sub",
            "/Media/Sub/empty.mkv",
            zeros,
            false,
            &mut ops,
            &mut removed,
        );
        assert!(ops.is_empty());
        assert!(removed.is_empty());
    }
}
