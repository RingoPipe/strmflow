use super::super::state::{
    is_dedupe_cancelled, DedupeGraphState, FileOpCounter, FilePlanAcc, FilePlanGroup, PlannedFileOp,
};
use super::{mismatch, zero_byte};
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::{is_truly_zero_byte_file, CloudNode, DriveDedupeOptions};
use std::collections::{HashMap, HashSet};

fn collect_duplicate_file_groups(
    state: &mut DedupeGraphState,
) -> Vec<(String, String, String, Vec<CloudNode>)> {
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
    dup_file_groups
}

fn is_identical_normal_group(normal_files: &[CloudNode]) -> bool {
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
    same_size && same_md5
}

fn plan_identical_normal_group(
    ppath: &str,
    fpath: &str,
    normal_files: &[CloudNode],
    acc: &mut FilePlanAcc,
) {
    let kept = &normal_files[0];
    for dup in &normal_files[1..] {
        acc.planned_removed_ids.insert(dup.id.clone());
        acc.planned_file_ops.push(PlannedFileOp::Trash {
            node_id: dup.id.clone(),
            fpath: fpath.to_string(),
            hint_path: ppath.to_string(),
            hint_is_dir: true,
            hint_is_deleted: false,
            action_kind: "trash_identical_file",
            detail: format!(
                "内容一致 ({})，保留 {}，副本移入回收站",
                SyncCoordinator::format_human_bytes(kept.size),
                kept.id
            ),
            err_prefix: "回收重复文件",
            counter: FileOpCounter::Identical,
        });
    }
}

pub(in super::super) fn plan_duplicate_file_ops(
    opts: &DriveDedupeOptions,
    control: Option<&JobControl>,
    state: &mut DedupeGraphState,
) -> (Vec<PlannedFileOp>, HashSet<String>) {
    let dup_file_groups = collect_duplicate_file_groups(state);

    let mut acc = FilePlanAcc {
        sibling_names_cache: HashMap::new(),
        planned_file_ops: Vec::new(),
        planned_removed_ids: HashSet::new(),
    };

    for (ppath, pid, name, list) in dup_file_groups {
        if is_dedupe_cancelled(control) {
            break;
        }
        let fpath = format!("{}/{}", ppath.trim_end_matches('/'), name);
        let (zero_files, mut normal_files): (Vec<CloudNode>, Vec<CloudNode>) =
            list.into_iter().partition(is_truly_zero_byte_file);

        if !zero_files.is_empty() {
            zero_byte::plan_duplicate_zero_byte_files(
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

        if is_identical_normal_group(&normal_files) {
            if !opts.dedupe_identical_files {
                continue;
            }
            plan_identical_normal_group(&ppath, &fpath, &normal_files, &mut acc);
        } else {
            let group = FilePlanGroup {
                ppath: &ppath,
                pid: &pid,
                name: &name,
                fpath: &fpath,
            };
            mismatch::plan_size_mismatch_group(opts, &group, &mut normal_files, &mut acc, state);
        }
    }
    (acc.planned_file_ops, acc.planned_removed_ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_file(id: &str, size: i64, md5: &str) -> CloudNode {
        CloudNode {
            id: id.to_string(),
            drive_id: "drv1".to_string(),
            parent_id: "p1".to_string(),
            name: "ep1.mkv".to_string(),
            mime_type: "video/x-matroska".to_string(),
            is_dir: false,
            size,
            md5_checksum: md5.to_string(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }
    }

    #[test]
    fn is_identical_normal_group_handles_size_and_optional_md5_matching() {
        assert!(is_identical_normal_group(&[
            make_file("a", 1024, "abc"),
            make_file("b", 1024, "abc"),
        ]));
        // Empty md5 on one copy still treats same-size files as identical
        assert!(is_identical_normal_group(&[
            make_file("a", 1024, ""),
            make_file("b", 1024, "abc"),
        ]));
        assert!(!is_identical_normal_group(&[
            make_file("a", 1024, "abc"),
            make_file("b", 1024, "def"),
        ]));
        assert!(!is_identical_normal_group(&[
            make_file("a", 1024, "abc"),
            make_file("b", 2048, "abc"),
        ]));
    }
}
