use crate::engine::{ReconcileOutcome, SyncCoordinator};
use crate::filemanager::notify_rclone_paths;
use crate::integrations::RcloneRefreshHint;
use crate::models::CloudNode;
use tokio::task::JoinSet;

pub(super) type CloudRenameItem = (String, String, String, Option<CloudNode>, Option<String>);
pub(super) type CloudRenameOutcome =
    std::result::Result<(String, String, String, Option<CloudNode>, Option<String>), String>;

pub(super) fn push_rename_hints(
    hints: &mut Vec<RcloneRefreshHint>,
    old_path: Option<String>,
    new_path: Option<String>,
    is_dir: bool,
) {
    if let Some(op) = old_path {
        hints.push(RcloneRefreshHint {
            path: op,
            is_dir,
            is_deleted: true,
        });
    }
    if let Some(np) = new_path {
        hints.push(RcloneRefreshHint {
            path: np,
            is_dir,
            is_deleted: false,
        });
    }
}

pub(super) struct CloudBatchRenameReconcileGuard {
    coord: SyncCoordinator,
    drive_id: String,
    pub(super) join_set: JoinSet<CloudRenameOutcome>,
    pub(super) succeeded_items: Vec<CloudRenameItem>,
    armed: bool,
}

impl CloudBatchRenameReconcileGuard {
    pub(super) fn new(coord: &SyncCoordinator, drive_id: String) -> Self {
        Self {
            coord: coord.clone(),
            drive_id,
            join_set: JoinSet::new(),
            succeeded_items: Vec::new(),
            armed: true,
        }
    }

    pub(super) fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for CloudBatchRenameReconcileGuard {
    fn drop(&mut self) {
        if self.armed {
            while let Some(res) = self.join_set.try_join_next() {
                if let Ok(Ok(item)) = res {
                    self.succeeded_items.push(item);
                }
            }
        }
        self.join_set.abort_all();
        if !self.armed
            || self.succeeded_items.is_empty()
            || self.coord.is_shutting_down()
            || tokio::runtime::Handle::try_current().is_err()
        {
            return;
        }
        let coord = self.coord.clone();
        let drive_id = self.drive_id.clone();
        let succeeded_items = std::mem::take(&mut self.succeeded_items);
        let _ = self.coord.spawn_background_task(async move {
            let (hints, errs) =
                reconcile_succeeded_cloud_renames(&coord, &drive_id, &succeeded_items).await;
            for err in errs {
                coord.emit_log("WARN", "FileManager", err);
            }
            notify_rclone_paths(&coord, hints).await;
        });
    }
}

pub(super) async fn reconcile_succeeded_cloud_renames(
    coord: &SyncCoordinator,
    drive_id: &str,
    succeeded_items: &[CloudRenameItem],
) -> (Vec<RcloneRefreshHint>, Vec<String>) {
    let mut hints = Vec::new();
    let mut errors = Vec::new();
    match coord
        .reconcile_drive_after_cloud_mutation(
            drive_id,
            "FileManagerBatchRename",
            succeeded_items.len(),
        )
        .await
    {
        Ok(
            ReconcileOutcome::Committed
            | ReconcileOutcome::Deferred
            | ReconcileOutcome::FallbackRequired,
        ) => {}
        Ok(ReconcileOutcome::Untokenized) => {
            let updates: Vec<(String, String)> = succeeded_items
                .iter()
                .map(|(id, _, clean_new, _, _)| (id.clone(), clean_new.clone()))
                .collect();
            let db_res = {
                let drive_lock = coord.lock_for_drive(drive_id);
                let _guard = drive_lock.lock().await;
                coord
                    .db
                    .update_nodes_name_and_resolve_paths_batch(&updates)
                    .await
            };
            match db_res {
                Ok(mut new_paths) => {
                    for (id, _, _, old_node, old_p) in succeeded_items {
                        let new_p = new_paths.remove(id).flatten();
                        let is_dir = old_node.as_ref().map(|n| n.is_dir).unwrap_or(false);
                        push_rename_hints(&mut hints, old_p.clone(), new_p, is_dir);
                    }
                }
                Err(e) => {
                    errors.push(format!("更新本地目录树失败: {}", e));
                }
            }
        }
        Err(e) => {
            errors.push(format!("批量重命名后同步追平失败: {}", e));
        }
    }
    (hints, errors)
}
