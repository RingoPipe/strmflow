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
