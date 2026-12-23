use super::super::state::{
    DedupeGraphState, FileOpCounter, FilePlanAcc, FilePlanGroup, PlannedFileOp,
};
use crate::engine::SyncCoordinator;
use crate::models::{CloudNode, DriveDedupeOptions, SizeMismatchPolicy};

fn resolve_effective_policy(policy: SizeMismatchPolicy, name: &str) -> SizeMismatchPolicy {
    match policy {
        SizeMismatchPolicy::SmartByType => {
            if SyncCoordinator::is_video_filename_for_dedupe(name) {
                SizeMismatchPolicy::KeepLargest
            } else {
                SizeMismatchPolicy::KeepNewestValid
            }
        }
        other => other,
    }
}

pub(super) fn plan_size_mismatch_group(
    opts: &DriveDedupeOptions,
    group: &FilePlanGroup<'_>,
    normal_files: &mut [CloudNode],
    acc: &mut FilePlanAcc,
    state: &mut DedupeGraphState,
) {
    let effective_policy = resolve_effective_policy(opts.size_mismatch_policy, group.name);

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
