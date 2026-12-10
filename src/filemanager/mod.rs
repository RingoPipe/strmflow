mod browse;
mod rename;
mod security;
mod sync;
mod transfer;
mod types;

pub use browse::{
    list_directory, list_storage_media, open_raw_stream, preview_file, save_file_content,
    search_files,
};
pub use rename::{
    classify_media_kind, compute_batch_rename_preview, execute_batch_rename, preview_batch_rename,
    rename_item,
};
pub use security::{
    canonicalize_clean, collect_allowed_local_roots, has_operator_allowed_local_roots,
    init_local_root, is_access_denied_error, is_direct_symlink, is_in_data_dir,
    is_protected_system_path, is_protected_system_path_lexical, path_to_display_slash,
    resolve_allowed_existing_path, resolve_allowed_target_path,
    resolve_operator_allowed_local_bases, strip_trailing_separators, strip_windows_verbatim_prefix,
    strip_windows_verbatim_prefix_str, validate_configured_local_root, validate_log_dir,
    validate_mount_sign_file, validate_mount_sign_file_lexical,
    validate_mount_sign_file_with_policy, validate_single_name, MountSignFilePolicy,
    ACCESS_DENIED_PREFIX,
};
pub use sync::{
    compare_cloud_vs_local_strm, notify_refresh_paths, organize_local_dir, sync_selected_from_cloud,
};
pub use transfer::{delete_items, mkdir, transfer_items};
pub use types::*;

use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::models::{CloudNode, DriveRecord, GoogleAccount, PoolScheduleStrategy};
use anyhow::{bail, Result};

fn ensure_cloud_node_belongs_to_drive(node: &CloudNode, expected_drive_id: &str) -> Result<()> {
    if node.drive_id != expected_drive_id {
        bail!(
            "{}云端节点 '{}' 属于网盘 '{}'，与请求网盘 '{}' 不匹配",
            ACCESS_DENIED_PREFIX,
            node.id,
            node.drive_id,
            expected_drive_id
        );
    }
    Ok(())
}

async fn notify_rclone_paths(coord: &SyncCoordinator, hints: Vec<RcloneRefreshHint>) {
    if hints.is_empty() {
        return;
    }
    if let Ok(cfg) = coord.db.load_config() {
        let logs = coord
            .dispatcher
            .notify_rclone(
                &cfg.rclone_shared_mappings,
                &cfg.rclone_targets,
                &hints,
                true,
            )
            .await;
        for msg in logs {
            coord.emit_log("INFO", "Rclone", msg);
        }
    }
}

async fn resolve_drive_writable_pool_or_err(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    primary_acc: &GoogleAccount,
    require_trash_move: bool,
    action_desc: &str,
) -> Result<(Vec<GoogleAccount>, String, PoolScheduleStrategy, u64)> {
    let (accts, pkey, strat, cd) = coord
        .resolve_drive_write_pool(drive, primary_acc, None, require_trash_move)
        .await;
    if accts.is_empty() {
        bail!(
            "{}目标网盘「{}」无可用可写账号（主账号已开启只读保护或权限不足且号池无可用可写账号），禁止{}",
            ACCESS_DENIED_PREFIX,
            drive.drive_name,
            action_desc
        );
    }
    Ok((accts, pkey, strat, cd))
}
