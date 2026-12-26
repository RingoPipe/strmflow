use super::super::types::{MediaCatalogMigrateItemReq, MediaCatalogMigrateResp, MergeVersionsReq};
use super::super::version_merge::merge_version_filenames;
use super::context::{ensure_cloud_child_folder, join_confined_child, MigrationContext};
use super::metadata::{
    copy_season_shared_metadata_non_destructive, copy_show_root_metadata_non_destructive,
};
use super::transfer::apply_transfer_result;
use crate::filemanager::{transfer_items_with_migration, validate_single_name, FmTransferReq};
use crate::models::{CloudNode, SharedMetaSyncMode};
use std::collections::HashSet;

async fn merge_migrated_version_filenames(
    ctx: &MigrationContext<'_>,
    item: &MediaCatalogMigrateItemReq,
    show_node: &CloudNode,
    dst_target_id: &str,
    file_ids: Vec<String>,
    out: &mut MediaCatalogMigrateResp,
) {
    let merge_file_ids = if ctx.src_drive.drive_id == ctx.dst_drive.drive_id {
        file_ids
    } else {
        let d_id = ctx.dst_drive.drive_id.clone();
        let folder_id_for_list = dst_target_id.to_string();
        ctx.coord
            .db
            .run_blocking(move |db| {
                let children = db.list_children(&d_id, &folder_id_for_list)?;
                Ok(children
                    .into_iter()
                    .filter(|c| !c.is_dir && !c.trashed)
                    .map(|c| c.id)
                    .collect::<Vec<_>>())
            })
            .await
            .unwrap_or_default()
    };
    if merge_file_ids.is_empty() {
        return;
    }
    match merge_version_filenames(
        ctx.coord,
        &MergeVersionsReq {
            task_id: ctx.req.dst_task_id.clone(),
            folder_id: show_node.id.clone(),
            season_number: item.season_number,
            file_ids: merge_file_ids,
            source_release_groups: item.merge_source_groups.clone(),
            target_release_group: item.merge_target_group.trim().to_string(),
            refresh_emby: ctx.req.refresh_emby,
        },
    )
    .await
    {
        Ok(mres) => out.errors.extend(mres.errors),
        Err(err) => out.errors.push(format!(
            "迁移后合并 '{}' 版本命名失败: {}",
            show_node.name, err
        )),
    }
}

pub(super) async fn migrate_version_item(
    ctx: &MigrationContext<'_>,
    item: &MediaCatalogMigrateItemReq,
    show_node: &CloudNode,
    out: &mut MediaCatalogMigrateResp,
) {
    let mut dedup_seen = HashSet::new();
    let file_ids: Vec<String> = item
        .file_ids
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && dedup_seen.insert(s.clone()))
        .collect();
    if file_ids.is_empty() {
        out.errors
            .push(format!("'{}' 未提供待迁移的版本文件列表", show_node.name));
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

    let mut season_dir_name = item.season_folder_name.trim().to_string();
    if season_dir_name.is_empty() && !item.season_folder_id.trim().is_empty() {
        let sfid_owned = item.season_folder_id.trim().to_string();
        if let Ok(Some(snode)) = ctx
            .coord
            .db
            .run_blocking(move |db| db.get_node(&sfid_owned))
            .await
        {
            if snode.drive_id == ctx.src_drive.drive_id && snode.is_dir && !snode.trashed {
                season_dir_name = snode.name;
            }
        }
    }
    if !season_dir_name.is_empty() && validate_single_name(&season_dir_name).is_err() {
        out.errors.push(format!(
            "'{}' 季目录名称非法: {}",
            show_node.name, season_dir_name
        ));
        return;
    }

    let (dst_target_id, dst_target_cloud_path, season_sub_opt) = if !season_dir_name.is_empty() {
        match ensure_cloud_child_folder(
            ctx.coord,
            &ctx.dst_drive,
            &dst_show_id,
            &dst_show_cloud_path,
            &season_dir_name,
        )
        .await
        {
            Ok((sid, spath)) => (sid, spath, Some(season_dir_name.clone())),
            Err(err) => {
                out.errors.push(format!(
                    "在目标任务创建季目录 '{}/{}' 失败: {}",
                    show_node.name, season_dir_name, err
                ));
                return;
            }
        }
    } else {
        (dst_show_id, dst_show_cloud_path, None)
    };

    let res = transfer_items_with_migration(
        ctx.coord,
        &FmTransferReq {
            src_medium: "gdrive".to_string(),
            src_drive_id: ctx.src_drive.drive_id.clone(),
            item_ids: file_ids.clone(),
            dst_medium: "gdrive".to_string(),
            dst_drive_id: ctx.dst_drive.drive_id.clone(),
            dst_path: dst_target_cloud_path,
            dst_folder_id: dst_target_id.clone(),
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
                    let season_sub_clone = season_sub_opt.clone();
                    let policy = ctx.policy;
                    let copied = tokio::task::spawn_blocking(move || {
                        let mut n = copy_show_root_metadata_non_destructive(
                            &src_show_local,
                            &dst_show_local,
                            policy,
                        );
                        if let Some(sdir) = season_sub_clone {
                            if let (Some(src_s), Some(dst_s)) = (
                                join_confined_child(&src_show_local, &sdir),
                                join_confined_child(&dst_show_local, &sdir),
                            ) {
                                n += copy_season_shared_metadata_non_destructive(
                                    &src_s, &dst_s, policy,
                                );
                            }
                        }
                        n
                    })
                    .await
                    .unwrap_or(0);
                    out.moved_meta_files += copied;
                }
            }
            if succeeded > 0
                && !item.merge_target_group.trim().is_empty()
                && !item.merge_source_groups.is_empty()
            {
                merge_migrated_version_filenames(
                    ctx,
                    item,
                    show_node,
                    &dst_target_id,
                    file_ids,
                    out,
                )
                .await;
            }
        }
        Err(err) => out.errors.push(format!(
            "迁移 '{}' 单版本 '{}' 失败: {}",
            show_node.name, item.version_key, err
        )),
    }
}
