use super::super::SyncCoordinator;
use super::state::{
    is_dedupe_cancelled, path_in_scope, DedupeGraphState, FileOpCounter, FilePlanAcc,
    FilePlanGroup, PlannedFileOp,
};
use crate::job_control::JobControl;
use crate::models::*;
use std::collections::{HashMap, HashSet};

pub(super) fn plan_duplicate_file_ops(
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
        if is_dedupe_cancelled(control) {
            break;
        }
        let fpath = format!("{}/{}", ppath.trim_end_matches('/'), name);
        let (zero_files, mut normal_files): (Vec<CloudNode>, Vec<CloudNode>) =
            list.into_iter().partition(is_truly_zero_byte_file);

        if !zero_files.is_empty() {
            plan_duplicate_zero_byte_files(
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
                        SyncCoordinator::format_human_bytes(kept.size),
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
            plan_size_mismatch_group(opts, &group, &mut normal_files, &mut acc, state);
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
            if SyncCoordinator::is_video_filename_for_dedupe(group.name) {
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
                        SyncCoordinator::format_human_bytes(kept.size),
                        SyncCoordinator::format_unix_ts_short(kept.modified_time),
                        SyncCoordinator::format_human_bytes(dup.size),
                        SyncCoordinator::format_unix_ts_short(dup.modified_time)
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
                        SyncCoordinator::format_human_bytes(kept.size),
                        SyncCoordinator::format_human_bytes(dup.size)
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
                let new_name =
                    SyncCoordinator::make_conflict_rename(&dup.name, existing_sibling_names);
                existing_sibling_names.insert(new_name.clone());
                acc.planned_file_ops.push(PlannedFileOp::Rename {
                    node_id: dup.id.clone(),
                    fpath: group.fpath.to_string(),
                    ppath: group.ppath.to_string(),
                    new_name: new_name.clone(),
                    detail: format!(
                        "大小不同 ({} vs {})，安全改名为 '{}' 共存",
                        SyncCoordinator::format_human_bytes(dup.size),
                        SyncCoordinator::format_human_bytes(kept.size),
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
                        SyncCoordinator::format_human_bytes(n.size),
                        SyncCoordinator::format_unix_ts_short(n.modified_time)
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

pub(super) fn plan_standalone_zero_byte_ops(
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
