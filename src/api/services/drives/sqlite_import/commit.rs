use super::super::super::{internal_service_err, ServiceError};
use crate::engine::SyncCoordinator;
use crate::models::{CloudNode, DriveRecord};

pub(super) async fn commit_imported_drive_trees(
    coord: &SyncCoordinator,
    mut prepared: Vec<(DriveRecord, Vec<CloudNode>)>,
) -> Result<usize, ServiceError> {
    let drives_imported = prepared.len();
    if prepared.is_empty() {
        return Ok(0);
    }

    if coord.is_shutting_down() {
        return Err(ServiceError::ServiceUnavailable("服务正在关闭".to_string()));
    }

    // Acquire maintenance_lock_for_drive before lock_for_drive in lexicographical drive_id
    // order to match SyncCoordinator's lock hierarchy and avoid AB-BA deadlocks.
    prepared.sort_by(|(a, _), (b, _)| a.drive_id.cmp(&b.drive_id));
    let mut maintenance_guards = Vec::with_capacity(prepared.len());
    for (rec, _) in &prepared {
        if coord.is_shutting_down() {
            return Err(ServiceError::ServiceUnavailable("服务正在关闭".to_string()));
        }
        maintenance_guards.push(
            coord
                .maintenance_lock_for_drive(&rec.drive_id)
                .lock_owned()
                .await,
        );
    }
    let mut drive_guards = Vec::with_capacity(prepared.len());
    for (rec, _) in &prepared {
        if coord.is_shutting_down() {
            return Err(ServiceError::ServiceUnavailable("服务正在关闭".to_string()));
        }
        drive_guards.push(coord.lock_for_drive(&rec.drive_id).lock_owned().await);
    }
    if coord.is_shutting_down() {
        return Err(ServiceError::ServiceUnavailable("服务正在关闭".to_string()));
    }

    let write_res = coord
        .db
        .run_blocking_write(move |db| db.import_drive_trees_atomic(&prepared))
        .await;
    drop(drive_guards);
    drop(maintenance_guards);
    write_res.map_err(internal_service_err)?;

    coord
        .db
        .checkpoint_wal_best_effort("replace_drive_tree", crate::db::BULK_WAL_CHECKPOINT_TIMEOUT)
        .await;
    Ok(drives_imported)
}
