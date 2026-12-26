use super::fs_move::stash_local_meta_to_dir;
use super::types::{ResolvedTaskBinding, StashFingerprintEntry, MOVE_STASH_DIR_NAME};
use crate::db::CrossDriveMoveStashRecord;
use crate::engine::SyncCoordinator;
use crate::models::{AppConfig, CloudNode};
use crate::path_utils::to_windows_io_path;
use anyhow::Result;
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const CLAIMED_RECEIPT_RETENTION_SECS: i64 = 24 * 3600;

pub(super) fn now_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

pub(super) fn stash_ttl_secs(cfg: &AppConfig) -> i64 {
    let mins = cfg
        .strm_defaults
        .cross_drive_stash_ttl_minutes
        .clamp(1, 120);
    i64::from(mins).saturating_mul(60)
}

pub(super) fn build_fingerprint_json(files: &[(CloudNode, String)]) -> String {
    let entries: Vec<StashFingerprintEntry> = files
        .iter()
        .filter(|(n, _)| !n.is_dir)
        .take(64)
        .map(|(n, rel)| StashFingerprintEntry {
            file_id: n.id.clone(),
            rel_path: rel.clone(),
            md5_checksum: n.md5_checksum.clone(),
            size: n.size,
        })
        .collect();
    serde_json::to_string(&entries).unwrap_or_else(|_| "[]".to_string())
}

pub(super) fn fingerprint_matches_incoming(
    stash_rec: &CrossDriveMoveStashRecord,
    incoming_file_id: &str,
    incoming_name: &str,
    incoming_is_dir: bool,
    incoming_files: &[(CloudNode, String)],
) -> bool {
    if stash_rec.is_dir != incoming_is_dir {
        return false;
    }
    if !incoming_file_id.is_empty() && stash_rec.file_id == incoming_file_id {
        return true;
    }
    let entries: Vec<StashFingerprintEntry> =
        serde_json::from_str(&stash_rec.fingerprint_json).unwrap_or_default();
    if entries.is_empty() || incoming_files.is_empty() {
        return false;
    }

    let stash_ids: HashSet<&str> = entries
        .iter()
        .map(|e| e.file_id.as_str())
        .filter(|s| !s.is_empty())
        .collect();
    if incoming_files
        .iter()
        .any(|(n, _)| !n.id.is_empty() && stash_ids.contains(n.id.as_str()))
    {
        return true;
    }

    if !stash_rec.item_name.eq_ignore_ascii_case(incoming_name) {
        return false;
    }

    let stash_md5s: HashSet<&str> = entries
        .iter()
        .map(|e| e.md5_checksum.as_str())
        .filter(|s| !s.is_empty())
        .collect();
    if !stash_md5s.is_empty()
        && incoming_files.iter().any(|(n, _)| {
            !n.md5_checksum.is_empty() && stash_md5s.contains(n.md5_checksum.as_str())
        })
    {
        return true;
    }

    let stash_rel_sizes: HashSet<(&str, i64)> = entries
        .iter()
        .filter(|e| e.size > 0)
        .map(|e| (e.rel_path.as_str(), e.size))
        .collect();
    if stash_rel_sizes.is_empty() {
        return false;
    }
    let matched = incoming_files
        .iter()
        .filter(|(n, rel)| stash_rel_sizes.contains(&(rel.as_str(), n.size)))
        .count();
    matched.saturating_mul(2) >= stash_rel_sizes.len().min(incoming_files.len()).max(1)
}

pub(super) struct ClaimedMoveReceipt<'a> {
    pub src_drive_id: &'a str,
    pub src_task_id: &'a str,
    pub file_id: &'a str,
    pub is_dir: bool,
    pub item_name: &'a str,
    pub src_rel_path: &'a str,
    pub dst_drive_id: &'a str,
}

pub(super) async fn record_claimed_move_receipt(
    coord: &SyncCoordinator,
    receipt: ClaimedMoveReceipt<'_>,
) {
    let now = now_epoch_secs();
    let rec = CrossDriveMoveStashRecord {
        id: Uuid::new_v4().to_string(),
        src_drive_id: receipt.src_drive_id.to_string(),
        src_task_id: receipt.src_task_id.to_string(),
        file_id: receipt.file_id.to_string(),
        is_dir: receipt.is_dir,
        item_name: receipt.item_name.to_string(),
        src_rel_path: receipt.src_rel_path.to_string(),
        src_local_path: String::new(),
        stash_dir_path: String::new(),
        fingerprint_json: "[]".to_string(),
        meta_count: 0,
        created_at: now,
        expires_at: now.saturating_add(CLAIMED_RECEIPT_RETENTION_SECS),
        claimed_by_drive_id: receipt.dst_drive_id.to_string(),
        claimed_at: Some(now),
    };
    if let Err(err) = coord.db.insert_cross_drive_move_stash(rec).await {
        tracing::warn!(
            src_drive_id = %receipt.src_drive_id,
            file_id = %receipt.file_id,
            error = %err,
            "Failed to record claimed cross-drive move receipt"
        );
    }
}

pub(super) struct PendingStashInput<'a> {
    pub file_id: &'a str,
    pub is_dir: bool,
    pub item_name: &'a str,
    pub subtree_files: &'a [(CloudNode, String)],
    pub protect_subtitles: bool,
}

pub(super) async fn create_pending_cross_drive_stash(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    src_binding: &ResolvedTaskBinding,
    input: PendingStashInput<'_>,
) -> Result<Option<CrossDriveMoveStashRecord>> {
    let stash_id = Uuid::new_v4().to_string();
    let stash_dir = src_binding
        .mapping_strm_root
        .join(MOVE_STASH_DIR_NAME)
        .join(&stash_id);
    let src_local = src_binding.local_path.clone();
    let src_stop_root = src_binding.mapping_strm_root.clone();
    let stash_dir_clone = stash_dir.clone();
    let item_name_owned = input.item_name.to_string();
    let is_dir = input.is_dir;
    let protect_subtitles = input.protect_subtitles;

    let meta_count = tokio::task::spawn_blocking(move || {
        stash_local_meta_to_dir(
            &src_local,
            &stash_dir_clone,
            &src_stop_root,
            is_dir,
            &item_name_owned,
            protect_subtitles,
        )
    })
    .await??;

    if meta_count == 0 {
        let _ = tokio::task::spawn_blocking(move || {
            let _ = std::fs::remove_dir_all(to_windows_io_path(&stash_dir));
        })
        .await;
        return Ok(None);
    }

    let now = now_epoch_secs();
    let rec = CrossDriveMoveStashRecord {
        id: stash_id,
        src_drive_id: src_binding.drive.drive_id.clone(),
        src_task_id: src_binding.task.id.clone(),
        file_id: input.file_id.to_string(),
        is_dir: input.is_dir,
        item_name: input.item_name.to_string(),
        src_rel_path: src_binding.rel_path.clone(),
        src_local_path: src_binding.local_path.to_string_lossy().to_string(),
        stash_dir_path: stash_dir.to_string_lossy().to_string(),
        fingerprint_json: build_fingerprint_json(input.subtree_files),
        meta_count,
        created_at: now,
        expires_at: now.saturating_add(stash_ttl_secs(cfg)),
        claimed_by_drive_id: String::new(),
        claimed_at: None,
    };
    if let Err(err) = coord.db.insert_cross_drive_move_stash(rec.clone()).await {
        let _ = tokio::task::spawn_blocking(move || {
            let _ = std::fs::remove_dir_all(to_windows_io_path(&stash_dir));
        })
        .await;
        return Err(err);
    }
    Ok(Some(rec))
}

pub(super) async fn find_and_claim_matching_stash(
    coord: &SyncCoordinator,
    dst_drive_id: &str,
    file_id: &str,
    item_name: &str,
    is_dir: bool,
    incoming_files: &[(CloudNode, String)],
) -> Result<Option<CrossDriveMoveStashRecord>> {
    let now = now_epoch_secs();
    if let Some(rec) = coord
        .db
        .find_unclaimed_move_stash_by_file_id(file_id, now)
        .await?
    {
        if rec.src_drive_id != dst_drive_id
            && coord
                .db
                .mark_move_stash_claimed(&rec.id, dst_drive_id, now)
                .await?
        {
            return Ok(Some(rec));
        }
    }

    let candidates = coord.db.list_unclaimed_move_stashes(now).await?;
    for rec in candidates {
        if rec.src_drive_id == dst_drive_id {
            continue;
        }
        if fingerprint_matches_incoming(&rec, file_id, item_name, is_dir, incoming_files)
            && coord
                .db
                .mark_move_stash_claimed(&rec.id, dst_drive_id, now)
                .await?
        {
            return Ok(Some(rec));
        }
    }
    Ok(None)
}

pub async fn sweep_expired_move_stashes(coord: &SyncCoordinator) -> Result<usize> {
    let now = now_epoch_secs();
    let expired = coord.db.list_expired_unclaimed_move_stashes(now).await?;
    let mut swept = 0usize;
    for rec in expired {
        let stash_path = PathBuf::from(&rec.stash_dir_path);
        if !rec.stash_dir_path.trim().is_empty() {
            let remove_res = tokio::task::spawn_blocking(move || {
                let io = to_windows_io_path(&stash_path);
                match std::fs::remove_dir_all(io.as_ref()) {
                    Ok(()) => Ok(()),
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(err) => Err(err),
                }
            })
            .await;
            match remove_res {
                Ok(Ok(())) => {}
                Ok(Err(err)) => {
                    tracing::warn!(
                        stash_id = %rec.id,
                        path = %rec.stash_dir_path,
                        error = %err,
                        "Failed to remove expired cross-drive move stash directory"
                    );
                    continue;
                }
                Err(join_err) => {
                    tracing::warn!(
                        stash_id = %rec.id,
                        path = %rec.stash_dir_path,
                        error = %join_err,
                        "Expired cross-drive move stash cleanup task panicked"
                    );
                    continue;
                }
            }
        }
        if coord.db.delete_move_stash_by_id(&rec.id).await.is_ok() {
            swept += 1;
        }
    }
    let _ = coord
        .db
        .prune_old_claimed_move_stashes(now.saturating_sub(CLAIMED_RECEIPT_RETENTION_SECS))
        .await;
    Ok(swept)
}
