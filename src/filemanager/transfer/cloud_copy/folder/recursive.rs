use super::super::accounts::filter_cross_drive_copy_accounts;
use super::super::reconcile::rollback_partial_folder_copy;
use super::files::copy_cloud_folder_files;
use super::levels::create_cloud_folder_levels;
use super::plan::build_folder_file_jobs;
use super::types::{FolderCopyError, FolderCopyPool};
use crate::engine::SyncCoordinator;
use crate::filemanager::CloudWritePool;
use crate::models::CloudNode;
#[cfg(test)]
use crate::models::GoogleAccount;
use anyhow::{anyhow, Result};
use std::collections::HashMap;

pub(in crate::filemanager::transfer::cloud_copy) async fn copy_cloud_folder_recursive_with_pool(
    coord: &SyncCoordinator,
    dst_pool: &CloudWritePool,
    src_folder: &CloudNode,
    dst_parent_id: &str,
) -> std::result::Result<(usize, CloudNode), Box<FolderCopyError>> {
    let pre_root_err = |error: anyhow::Error| {
        Box::new(FolderCopyError {
            error,
            new_root: None,
            mutated_count: 0,
            rolled_back: false,
        })
    };

    if dst_pool.accts.is_empty() {
        return Err(pre_root_err(anyhow!(
            "目标网盘无可用可写账号（主账号已开启只读保护且号池无可用可写账号），无法复制目录"
        )));
    }

    let sub = coord
        .db
        .list_subtree_files_with_rel_path(&src_folder.drive_id, &src_folder.id)
        .await
        .map_err(pre_root_err)?;
    let (dirs, files): (Vec<_>, Vec<_>) = sub.into_iter().map(|(n, _)| n).partition(|n| n.is_dir);

    let file_copy_accts = filter_cross_drive_copy_accounts(
        coord,
        &src_folder.drive_id,
        &dst_pool.drive_id,
        &dst_pool.accts,
    )
    .await
    .map_err(pre_root_err)?;
    if !files.is_empty() && file_copy_accts.is_empty() {
        return Err(pre_root_err(anyhow!(
            "目标网盘写号池中无可用账号具备源网盘 ({}) 读取权限，无法跨盘复制文件",
            src_folder.drive_id
        )));
    }

    let persist_to_db = coord
        .db
        .get_drive(&dst_pool.drive_id)
        .await
        .map_err(pre_root_err)?
        .map(|d| d.start_page_token.trim().is_empty())
        .unwrap_or(false);

    let dir_pool = FolderCopyPool {
        dst_drive_id: &dst_pool.drive_id,
        write_accts: &dst_pool.accts,
        pool_key: &dst_pool.pool_key,
        strategy: dst_pool.strategy,
        cooldown_secs: dst_pool.cooldown_secs,
        persist_to_db,
    };
    let new_root = coord
        .gdrive
        .pool()
        .create_folder_pooled(
            dir_pool.call_ctx(),
            dir_pool.dst_drive_id,
            dst_parent_id,
            &src_folder.name,
        )
        .await
        .map_err(pre_root_err)?;

    let mut mutated_count = 1usize;
    let copy_body: Result<()> = async {
        if persist_to_db {
            let drive_lock = coord.lock_for_drive(&dst_pool.drive_id);
            let _guard = drive_lock.lock().await;
            coord
                .db
                .upsert_nodes_batch(std::slice::from_ref(&new_root))
                .await?;
        }

        let mut id_map: HashMap<String, String> = HashMap::new();
        id_map.insert(src_folder.id.clone(), new_root.id.clone());

        let max_streams = crate::gdrive::auto_cloud_write_streams(dst_pool.accts.len(), 0).max(1);
        create_cloud_folder_levels(
            coord,
            &dir_pool,
            dirs,
            max_streams,
            &mut id_map,
            &mut mutated_count,
        )
        .await?;

        let file_jobs = build_folder_file_jobs(files, &id_map)?;
        let file_pool = FolderCopyPool {
            write_accts: &file_copy_accts,
            ..dir_pool
        };
        copy_cloud_folder_files(coord, &file_pool, file_jobs, &mut mutated_count).await
    }
    .await;

    match copy_body {
        Ok(()) => Ok((mutated_count, new_root)),
        Err(error) => {
            let rolled_back = rollback_partial_folder_copy(
                coord,
                &dst_pool.drive_id,
                &new_root.id,
                persist_to_db,
            )
            .await;
            Err(Box::new(FolderCopyError {
                error,
                new_root: Some(new_root),
                mutated_count,
                rolled_back,
            }))
        }
    }
}

#[cfg(test)]
pub(in crate::filemanager::transfer) async fn copy_cloud_folder_recursive(
    coord: &SyncCoordinator,
    dst_drive: &crate::models::DriveRecord,
    dst_acc: &GoogleAccount,
    src_folder: &CloudNode,
    dst_parent_id: &str,
) -> Result<(usize, CloudNode)> {
    let (w_accts, w_pkey, w_strat, w_cd) = coord
        .resolve_drive_write_pool(dst_drive, dst_acc, None, false)
        .await;
    let dst_pool = CloudWritePool {
        drive_id: dst_drive.drive_id.clone(),
        accts: w_accts,
        pool_key: w_pkey,
        strategy: w_strat,
        cooldown_secs: w_cd,
    };
    copy_cloud_folder_recursive_with_pool(coord, &dst_pool, src_folder, dst_parent_id)
        .await
        .map_err(|e| e.error)
}
