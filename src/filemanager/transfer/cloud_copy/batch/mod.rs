mod dirs;
mod files;
mod trash;

use self::dirs::copy_top_level_dirs;
use self::files::copy_top_level_files_pooled;
use self::trash::{trash_copied_sources_pooled, SourceTrashOutcome, TrashCandidate};
use super::reconcile::{reconcile_copy_batch_drives, CopyBatchMutations};
use crate::engine::media_migrate::{
    execute_fm_move_migration, CloudMovedItem, FmMoveMigrationOpts, FmMoveMigrationSummary,
};
use crate::engine::SyncCoordinator;
use crate::filemanager::transfer::cloud::CloudTransferContext;
use crate::filemanager::types::FmOpResult;
use crate::integrations::RcloneRefreshHint;
use crate::models::CloudNode;
use std::collections::HashMap;

type CopyJob = (CloudNode, Option<String>);

#[derive(Default)]
struct BatchDestinationState {
    dst_upserts: Vec<CloudNode>,
    dst_resolve_ids: Vec<String>,
    dst_targets: Vec<CloudNode>,
    dst_mutated_count: usize,
    trash_candidates: Vec<TrashCandidate>,
}

impl BatchDestinationState {
    fn record_copy_success(
        &mut self,
        src_node: CloudNode,
        old_path: Option<String>,
        success_msg: String,
        has_trash_pool: bool,
        out: &mut FmOpResult,
    ) {
        if has_trash_pool {
            self.trash_candidates.push(TrashCandidate {
                node: src_node,
                old_path,
                success_msg,
            });
        } else {
            out.succeeded += 1;
            out.messages.push(success_msg);
        }
    }
}

fn partition_batch_jobs(
    item_ids: &[String],
    nodes_map: &HashMap<String, CopyJob>,
    out: &mut FmOpResult,
) -> (Vec<CopyJob>, Vec<CopyJob>) {
    let mut dir_jobs: Vec<CopyJob> = Vec::new();
    let mut file_jobs: Vec<CopyJob> = Vec::new();
    for id in item_ids {
        let clean_id = id.trim();
        let Some((node, old_p)) = nodes_map.get(clean_id) else {
            out.failed += 1;
            out.errors.push(format!("未找到云端节点 {}", clean_id));
            continue;
        };
        if node.is_dir {
            dir_jobs.push((node.clone(), old_p.clone()));
        } else {
            file_jobs.push((node.clone(), old_p.clone()));
        }
    }
    (dir_jobs, file_jobs)
}

pub(in super::super) struct CloudCopyBatchRequest<'a> {
    pub(in super::super) src_drive_id: &'a str,
    pub(in super::super) item_ids: &'a [String],
    pub(in super::super) nodes_map: &'a HashMap<String, (CloudNode, Option<String>)>,
    pub(in super::super) migration: Option<&'a FmMoveMigrationOpts>,
}

#[cfg(test)]
pub(super) async fn copy_cloud_items_batch(
    coord: &SyncCoordinator,
    ctx: &CloudTransferContext,
    item_ids: &[String],
    nodes_map: &HashMap<String, (CloudNode, Option<String>)>,
    hints: &mut Vec<RcloneRefreshHint>,
    out: &mut FmOpResult,
) {
    let _ = copy_cloud_items_batch_with_migration(
        coord,
        ctx,
        CloudCopyBatchRequest {
            src_drive_id: "",
            item_ids,
            nodes_map,
            migration: None,
        },
        hints,
        out,
    )
    .await;
}

pub(in super::super) async fn copy_cloud_items_batch_with_migration(
    coord: &SyncCoordinator,
    ctx: &CloudTransferContext,
    req: CloudCopyBatchRequest<'_>,
    hints: &mut Vec<RcloneRefreshHint>,
    out: &mut FmOpResult,
) -> Option<FmMoveMigrationSummary> {
    let CloudCopyBatchRequest {
        src_drive_id,
        item_ids,
        nodes_map,
        migration,
    } = req;
    let (dir_jobs, file_jobs) = partition_batch_jobs(item_ids, nodes_map, out);
    let mut state = BatchDestinationState::default();
    let has_trash_pool = ctx.src_trash_pool.is_some();

    let copied_files = copy_top_level_files_pooled(coord, ctx, file_jobs, out).await;
    for (src_node, old_p, copied) in copied_files {
        state.dst_targets.push(copied.clone());
        state.dst_resolve_ids.push(copied.id.clone());
        state.dst_upserts.push(copied);
        state.dst_mutated_count += 1;
        let success_msg = format!("已复制 {}", src_node.name);
        state.record_copy_success(src_node, old_p, success_msg, has_trash_pool, out);
    }

    copy_top_level_dirs(coord, ctx, dir_jobs, &mut state, out).await;

    let trash_outcome = if let Some(ref trash_pool) = ctx.src_trash_pool {
        trash_copied_sources_pooled(coord, trash_pool, state.trash_candidates).await
    } else {
        SourceTrashOutcome::default()
    };
    out.succeeded += trash_outcome.succeeded_messages.len();
    out.messages.extend(trash_outcome.succeeded_messages);
    out.failed += trash_outcome.errors.len();
    out.errors.extend(trash_outcome.errors);

    let migration_summary = run_cross_drive_local_migration(
        coord,
        ctx,
        src_drive_id,
        migration,
        &trash_outcome.trashed_items,
        out,
    )
    .await;

    reconcile_copy_batch_drives(
        coord,
        ctx,
        CopyBatchMutations {
            dst_upserts: state.dst_upserts,
            dst_resolve_ids: state.dst_resolve_ids,
            dst_targets: state.dst_targets,
            dst_mutated_count: state.dst_mutated_count,
            deleted_dir_ids: trash_outcome.deleted_dir_ids,
            deleted_file_ids: trash_outcome.deleted_file_ids,
            deleted_hints: trash_outcome.deleted_hints,
        },
        hints,
        out,
    )
    .await;

    migration_summary
}

async fn run_cross_drive_local_migration(
    coord: &SyncCoordinator,
    ctx: &CloudTransferContext,
    src_drive_id: &str,
    migration: Option<&FmMoveMigrationOpts>,
    trashed_items: &[(CloudNode, Option<String>)],
    out: &mut FmOpResult,
) -> Option<FmMoveMigrationSummary> {
    let opts = migration.filter(|m| m.enabled)?;
    if trashed_items.is_empty() || src_drive_id.trim().is_empty() {
        return None;
    }
    let dst_fid = ctx.dst_fid.clone();
    let dst_fallback = format!("/{}", ctx.dst_drive.drive_name.trim_matches('/'));
    let dst_dir_path = coord
        .db
        .run_blocking(move |db| db.resolve_node_path(&dst_fid))
        .await
        .ok()
        .flatten()
        .unwrap_or(dst_fallback);
    let moved_items: Vec<CloudMovedItem> = trashed_items
        .iter()
        .filter_map(|(node, old_p)| {
            let src_cloud = old_p.as_ref()?.clone();
            let dst_cloud = format!("{}/{}", dst_dir_path.trim_end_matches('/'), node.name);
            Some(CloudMovedItem {
                file_id: node.id.clone(),
                item_name: node.name.clone(),
                is_dir: node.is_dir,
                src_cloud_path: src_cloud,
                dst_cloud_path: dst_cloud,
            })
        })
        .collect();
    if moved_items.is_empty() {
        return None;
    }
    match execute_fm_move_migration(
        coord,
        src_drive_id.trim(),
        &ctx.dst_drive.drive_id,
        opts,
        &moved_items,
    )
    .await
    {
        Ok(summary) => {
            out.messages.extend(summary.messages.clone());
            Some(summary)
        }
        Err(err) => {
            out.errors
                .push(format!("跨盘本地元数据联动迁移失败: {}", err));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_node(id: &str, name: &str, is_dir: bool) -> CloudNode {
        CloudNode {
            id: id.to_string(),
            drive_id: "drv-src".to_string(),
            name: name.to_string(),
            parent_id: "root".to_string(),
            is_dir,
            size: if is_dir { 0 } else { 1024 },
            mime_type: if is_dir {
                "application/vnd.google-apps.folder".to_string()
            } else {
                "video/x-matroska".to_string()
            },
            md5_checksum: String::new(),
            modified_time: 0,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }
    }

    fn empty_op_result() -> FmOpResult {
        FmOpResult {
            succeeded: 0,
            failed: 0,
            messages: Vec::new(),
            errors: Vec::new(),
        }
    }

    #[test]
    fn partition_batch_jobs_splits_dirs_files_and_records_missing() {
        let mut nodes_map = HashMap::new();
        nodes_map.insert(
            "d1".to_string(),
            (sample_node("d1", "Movies", true), Some("/Movies".into())),
        );
        nodes_map.insert(
            "f1".to_string(),
            (sample_node("f1", "clip.mkv", false), None),
        );

        let item_ids = vec![" d1 ".to_string(), "missing".to_string(), "f1".to_string()];
        let mut out = empty_op_result();
        let (dir_jobs, file_jobs) = partition_batch_jobs(&item_ids, &nodes_map, &mut out);

        assert_eq!(dir_jobs.len(), 1);
        assert_eq!(dir_jobs[0].0.id, "d1");
        assert_eq!(dir_jobs[0].1.as_deref(), Some("/Movies"));
        assert_eq!(file_jobs.len(), 1);
        assert_eq!(file_jobs[0].0.id, "f1");
        assert_eq!(out.failed, 1);
        assert_eq!(out.errors, vec!["未找到云端节点 missing".to_string()]);
    }

    #[test]
    fn record_copy_success_routes_between_trash_queue_and_immediate_output() {
        let mut state = BatchDestinationState::default();
        let mut out = empty_op_result();

        state.record_copy_success(
            sample_node("f1", "a.mkv", false),
            Some("/a.mkv".into()),
            "已复制 a.mkv".to_string(),
            false,
            &mut out,
        );
        assert_eq!(out.succeeded, 1);
        assert_eq!(out.messages, vec!["已复制 a.mkv".to_string()]);
        assert!(state.trash_candidates.is_empty());

        state.record_copy_success(
            sample_node("f2", "b.mkv", false),
            Some("/b.mkv".into()),
            "已复制 b.mkv".to_string(),
            true,
            &mut out,
        );
        assert_eq!(out.succeeded, 1);
        assert_eq!(state.trash_candidates.len(), 1);
        assert_eq!(state.trash_candidates[0].node.id, "f2");
        assert_eq!(
            state.trash_candidates[0].old_path.as_deref(),
            Some("/b.mkv")
        );
    }
}
