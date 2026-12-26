use super::super::types::{MediaCatalogMigrateItemReq, MediaCatalogMigrateResp};
use super::context::{ensure_cloud_child_folder, join_confined_child, MigrationContext};
use super::metadata::copy_show_root_metadata_non_destructive;
use crate::engine::media_migrate::FmMoveMigrationSummary;
use crate::filemanager::{transfer_items_with_migration, FmOpResult, FmTransferReq};
use crate::models::{CloudNode, SharedMetaSyncMode};

pub(in crate::media_catalog) fn apply_transfer_result(
    out: &mut MediaCatalogMigrateResp,
    op_res: FmOpResult,
    migration_summary: Option<FmMoveMigrationSummary>,
) -> usize {
    let succeeded = op_res.succeeded;
    out.migrated_items += succeeded;
    out.errors.extend(op_res.errors);
    if let Some(ms) = migration_summary {
        out.moved_meta_files += ms.moved_meta_files;
        out.regenerated_strms += ms.regenerated_strms;
        out.skipped_conflicts += ms.skipped_conflicts;
        out.errors.extend(ms.warnings);
    }
    succeeded
}

pub(super) async fn migrate_series_item(
    ctx: &MigrationContext<'_>,
    show_node: &CloudNode,
    out: &mut MediaCatalogMigrateResp,
) {
    let res = transfer_items_with_migration(
        ctx.coord,
        &FmTransferReq {
            src_medium: "gdrive".to_string(),
            src_drive_id: ctx.src_drive.drive_id.clone(),
            item_ids: vec![show_node.id.clone()],
            dst_medium: "gdrive".to_string(),
            dst_drive_id: ctx.dst_drive.drive_id.clone(),
            dst_path: ctx.base_dst_cloud_path.clone(),
            dst_folder_id: ctx.base_dst_folder_id.clone(),
            delete_source: true,
        },
        true,
        Some(&ctx.migration_opts),
    )
    .await;
    match res {
        Ok((op_res, migration_summary)) => {
            apply_transfer_result(out, op_res, migration_summary);
        }
        Err(err) => out
            .errors
            .push(format!("迁移 '{}' 失败: {}", show_node.name, err)),
    }
}

pub(super) async fn migrate_season_item(
    ctx: &MigrationContext<'_>,
    item: &MediaCatalogMigrateItemReq,
    show_node: &CloudNode,
    out: &mut MediaCatalogMigrateResp,
) {
    let sfid = item.season_folder_id.trim();
    if sfid.is_empty() {
        out.errors.push(format!(
            "'{}' 未检测到独立季子目录，请改用「迁移整部剧集」",
            show_node.name
        ));
        return;
    }
    let (dst_show_id, dst_show_cloud_path) = match ensure_cloud_child_folder(
        ctx.coord,
        &ctx.dst_drive,
        &ctx.base_dst_folder_id,
        &ctx.base_dst_cloud_path,
        &show_node.name,
    )
    .await
    {
        Ok(v) => v,
        Err(err) => {
            out.errors.push(format!(
                "在目标任务创建剧集父目录 '{}' 失败: {}",
                show_node.name, err
            ));
            return;
        }
    };
    let res = transfer_items_with_migration(
        ctx.coord,
        &FmTransferReq {
            src_medium: "gdrive".to_string(),
            src_drive_id: ctx.src_drive.drive_id.clone(),
            item_ids: vec![sfid.to_string()],
            dst_medium: "gdrive".to_string(),
            dst_drive_id: ctx.dst_drive.drive_id.clone(),
            dst_path: dst_show_cloud_path,
            dst_folder_id: dst_show_id,
            delete_source: true,
        },
        true,
        Some(&ctx.migration_opts),
    )
    .await;
    match res {
        Ok((op_res, migration_summary)) => {
            let succeeded = apply_transfer_result(out, op_res, migration_summary);
            if succeeded > 0 && ctx.req.shared_meta_mode == SharedMetaSyncMode::Copy {
                if let (Some(src_show_local), Some(dst_show_local)) = (
                    join_confined_child(&ctx.src_local_root, &show_node.name),
                    join_confined_child(&ctx.base_dst_local_dir, &show_node.name),
                ) {
                    let policy = ctx.policy;
                    let copied = tokio::task::spawn_blocking(move || {
                        copy_show_root_metadata_non_destructive(
                            &src_show_local,
                            &dst_show_local,
                            policy,
                        )
                    })
                    .await
                    .unwrap_or(0);
                    out.moved_meta_files += copied;
                }
            }
        }
        Err(err) => out
            .errors
            .push(format!("迁移 '{}' 单季失败: {}", show_node.name, err)),
    }
}
