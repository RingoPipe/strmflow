use crate::engine::SyncCoordinator;
use crate::filemanager::types::FmSyncSelectedResp;
use crate::models::CloudNode;

pub(super) async fn reconcile_uploaded_metadata(
    coord: &SyncCoordinator,
    drive_id: &str,
    uploaded_nodes: Vec<CloudNode>,
    out: &mut FmSyncSelectedResp,
) {
    if uploaded_nodes.is_empty() {
        return;
    }
    let should_fallback = match coord
        .reconcile_drive_after_cloud_mutation(
            drive_id,
            "FileManagerSyncSelected",
            uploaded_nodes.len(),
        )
        .await
    {
        Ok(outcome) => outcome.should_write_sqlite_fallback(),
        Err(e) => {
            coord.emit_log(
                "WARN",
                "FileManager",
                format!(
                    "文件管理同步回传 {} 个元数据后同步追平失败: {}",
                    uploaded_nodes.len(),
                    e
                ),
            );
            false
        }
    };
    if !should_fallback {
        return;
    }
    let drive_id_w = drive_id.to_string();
    let db_res = {
        let drive_lock = coord.lock_for_drive(drive_id);
        let _guard = drive_lock.lock().await;
        coord
            .db
            .run_blocking_write(move |db| {
                db.upsert_nodes_batch(&uploaded_nodes)?;
                db.refresh_drive_node_count(&drive_id_w)?;
                Ok(())
            })
            .await
    };
    if let Err(e) = db_res {
        out.errors.push(format!("更新本地目录树失败: {}", e));
    }
}
