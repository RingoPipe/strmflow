mod blocking;
mod browse;
mod download;
mod rename;
mod security;
mod sync;
mod transfer;
mod types;

pub(crate) use blocking::check_blocking_fs_cancelled;
pub use blocking::{
    is_blocking_fs_timeout_error, is_blocking_fs_unavailable_error, run_blocking_fs,
    run_blocking_fs_cancellable, BlockingFsTier, BLOCKING_FS_BULK_TIMEOUT,
    BLOCKING_FS_INTERACTIVE_TIMEOUT, BLOCKING_FS_TIMEOUT_PREFIX, BLOCKING_FS_UNAVAILABLE_PREFIX,
};
pub use browse::{
    list_directory, list_storage_media, open_raw_stream, preview_file, save_file_content,
    search_files,
};
pub use download::{
    open_download_stream, prepare_archive_plan, stream_prepared_archive, FmArchiveFormat,
    PreparedArchivePlan,
};
pub(crate) use rename::parse_episode_parts;
pub use rename::{
    classify_media_kind, compute_batch_rename_preview, execute_batch_rename, preview_batch_rename,
    recover_local_batch_rename_journals, rename_item, RenameJournalRecoveryReport,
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
pub use transfer::{delete_items, mkdir, transfer_items, transfer_items_with_migration};
pub use types::*;

use crate::engine::SyncCoordinator;
use crate::gdrive::PoolCallCtx;
use crate::integrations::RcloneRefreshHint;
use crate::models::{CloudNode, DriveRecord, GoogleAccount, PoolScheduleStrategy};
use anyhow::{anyhow, bail, Result};

#[derive(Clone)]
pub(super) struct CloudWritePool {
    pub(super) drive_id: String,
    pub(super) accts: Vec<GoogleAccount>,
    pub(super) pool_key: String,
    pub(super) strategy: PoolScheduleStrategy,
    pub(super) cooldown_secs: u64,
}

impl CloudWritePool {
    pub(super) fn call_ctx(&self) -> PoolCallCtx<'_> {
        PoolCallCtx {
            candidates: &self.accts,
            pool_key: &self.pool_key,
            strategy: self.strategy,
            cooldown_base_secs: self.cooldown_secs,
        }
    }
}

fn validate_cloud_id(raw_id: &str, label: &str) -> Result<String> {
    let trimmed = raw_id.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(|c| {
            c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\' | '?' | '#' | '&' | '%')
        })
    {
        bail!(
            "{}非法的{} '{}'（不能为空或包含空白、控制字符或路径/URL特殊字符）",
            ACCESS_DENIED_PREFIX,
            label,
            raw_id
        );
    }
    Ok(trimmed.to_string())
}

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

fn ensure_cloud_item_mutable_in_drive(
    db: &crate::db::BlockingReadDb,
    raw_item_id: &str,
    expected_drive_id: &str,
) -> Result<CloudNode> {
    let item_id = validate_cloud_id(raw_item_id, "云端节点 ID")?;
    if item_id == expected_drive_id || item_id.eq_ignore_ascii_case("root") {
        bail!(
            "{}禁止重命名或删除网盘根目录 '{}'",
            ACCESS_DENIED_PREFIX,
            item_id
        );
    }
    let node = db.get_node(&item_id)?.ok_or_else(|| {
        anyhow!(
            "{}云端节点 '{}' 不存在或未同步到网盘 '{}'",
            ACCESS_DENIED_PREFIX,
            item_id,
            expected_drive_id
        )
    })?;
    ensure_cloud_node_belongs_to_drive(&node, expected_drive_id)?;
    Ok(node)
}

fn resolve_cloud_folder_in_drive(
    db: &crate::db::BlockingReadDb,
    raw_folder_id: &str,
    expected_drive_id: &str,
) -> Result<String> {
    let trimmed = raw_folder_id.trim();
    if trimmed.is_empty() || trimmed == expected_drive_id {
        return Ok(expected_drive_id.to_string());
    }
    let folder_id = validate_cloud_id(trimmed, "云端目录 ID")?;
    if folder_id.eq_ignore_ascii_case("root") {
        bail!(
            "{}云端目录 '{}' 不属于网盘 '{}'",
            ACCESS_DENIED_PREFIX,
            folder_id,
            expected_drive_id
        );
    }
    let node = db.get_node(&folder_id)?.ok_or_else(|| {
        anyhow!(
            "{}目标云端目录 '{}' 不存在或未同步到网盘 '{}'",
            ACCESS_DENIED_PREFIX,
            folder_id,
            expected_drive_id
        )
    })?;
    ensure_cloud_node_belongs_to_drive(&node, expected_drive_id)?;
    if !node.is_dir {
        bail!(
            "{}目标云端节点 '{}' 不是目录",
            ACCESS_DENIED_PREFIX,
            folder_id
        );
    }
    Ok(node.id)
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
) -> Result<CloudWritePool> {
    let (accts, pool_key, strategy, cooldown_secs) = coord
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
    Ok(CloudWritePool {
        drive_id: drive.drive_id.clone(),
        accts,
        pool_key,
        strategy,
        cooldown_secs,
    })
}
