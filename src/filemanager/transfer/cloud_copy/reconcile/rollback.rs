use crate::db::CloudTransferDbBatch;
use crate::engine::SyncCoordinator;

pub(in super::super) async fn rollback_partial_folder_copy(
    coord: &SyncCoordinator,
    dst_drive_id: &str,
    new_root_id: &str,
    persist_to_db: bool,
) -> bool {
    let dst_drive_id_q = dst_drive_id.to_string();
    let drive_and_acc = coord
        .db
        .run_blocking(move |db| {
            let Some(drive) = db.get_drive(&dst_drive_id_q)? else {
                return Ok(None);
            };
            let Some(acc) = db.get_account(&drive.account_id)? else {
                return Ok(None);
            };
            Ok(Some((drive, acc)))
        })
        .await;
    let Ok(Some((dst_drive, dst_acc))) = drive_and_acc else {
        return false;
    };

    let (trash_accts, pool_key, strategy, cooldown_secs) = coord
        .resolve_drive_write_pool(&dst_drive, &dst_acc, None, true)
        .await;
    if trash_accts.is_empty() {
        coord.emit_log(
            "WARN",
            "FileManagerTransfer",
            format!(
                "目录复制中断，目标网盘 '{}' 无可回收权限账号，跳过回滚临时目录 {}",
                dst_drive.drive_name, new_root_id
            ),
        );
        return false;
    }

    match coord
        .gdrive
        .pool()
        .trash_file_pooled(
            &trash_accts,
            &pool_key,
            strategy,
            cooldown_secs,
            dst_drive_id,
            new_root_id,
        )
        .await
    {
        Ok(()) => {
            if persist_to_db {
                let db_batch = CloudTransferDbBatch {
                    deleted_dir_ids: vec![new_root_id.to_string()],
                    refresh_drive_ids: vec![dst_drive_id.to_string()],
                    ..Default::default()
                };
                let drive_lock = coord.lock_for_drive(dst_drive_id);
                let _guard = drive_lock.lock().await;
                if let Err(e) = coord.db.commit_cloud_transfer_batch(db_batch).await {
                    coord.emit_log(
                        "WARN",
                        "FileManagerTransfer",
                        format!("回滚后清理本地目录树 {} 失败: {}", new_root_id, e),
                    );
                    return false;
                }
            }
            true
        }
        Err(e) => {
            coord.emit_log(
                "WARN",
                "FileManagerTransfer",
                format!(
                    "目录复制中断后回滚目标目录 {} 失败，保留已写入状态等待同步追平: {}",
                    new_root_id, e
                ),
            );
            false
        }
    }
}
