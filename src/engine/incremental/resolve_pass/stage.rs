use crate::db::BlockingReadDb;
use crate::engine::incremental::{Pass1StagedBatch, StagedChange};
use crate::engine::SyncCoordinator;
use crate::gdrive::DriveChangeEntry;
use anyhow::Result;

pub(in crate::engine::incremental) async fn stage_incremental_pass1(
    coord: &SyncCoordinator,
    drive_id: &str,
    base_token: &str,
    raw_changes: Vec<DriveChangeEntry>,
) -> Result<Option<Pass1StagedBatch>> {
    let drive_id_owned = drive_id.to_string();
    let base_token_owned = base_token.to_string();
    coord
        .db
        .run_blocking(move |db| {
            stage_incremental_pass1_blocking(&db, &drive_id_owned, &base_token_owned, raw_changes)
        })
        .await
}

fn stage_incremental_pass1_blocking(
    db: &BlockingReadDb,
    drive_id: &str,
    base_token: &str,
    raw_changes: Vec<DriveChangeEntry>,
) -> Result<Option<Pass1StagedBatch>> {
    let cur_token = db
        .get_drive(drive_id)?
        .map(|d| d.start_page_token)
        .unwrap_or_default();
    if cur_token != base_token {
        return Ok(None);
    }
    let self_upload_ids: Vec<&str> = raw_changes
        .iter()
        .filter_map(|ch| ch.node.as_ref().map(|n| n.id.as_str()))
        .collect();
    let self_uploads = db
        .get_self_upload_md5s_batch(&self_upload_ids)
        .unwrap_or_default();
    let filtered_raw: Vec<DriveChangeEntry> = raw_changes
        .into_iter()
        .filter(|ch| {
            ch.node.as_ref().is_none_or(|n| {
                !BlockingReadDb::is_self_upload_match(&self_uploads, &n.id, &n.md5_checksum)
            })
        })
        .collect();
    let coalesced = SyncCoordinator::coalesce_raw_changes(filtered_raw);
    let coalesced_len = coalesced.len();
    let coalesced_ids: Vec<&str> = coalesced.iter().map(|ch| ch.file_id.as_str()).collect();
    let mut old_snapshots = db.get_nodes_with_paths_batch(&coalesced_ids)?;
    let mut staged_alive: Vec<StagedChange> = Vec::new();
    let mut staged_deleted: Vec<StagedChange> = Vec::new();
    for ch in coalesced {
        let (old_node, old_path) = match old_snapshots.remove(&ch.file_id) {
            Some((n, p)) => (Some(n), p),
            None => (None, None),
        };
        let is_dir = ch
            .node
            .as_ref()
            .map(|n| n.is_dir)
            .or_else(|| old_node.as_ref().map(|o| o.is_dir))
            .unwrap_or(false);
        let (old_parent_id, old_name, old_md5, old_size) = old_node
            .as_ref()
            .map(|o| {
                (
                    o.parent_id.clone(),
                    o.name.clone(),
                    o.md5_checksum.clone(),
                    o.size,
                )
            })
            .unwrap_or_default();

        let sc = StagedChange {
            entry: ch,
            is_dir,
            old_path,
            old_parent_id,
            old_name,
            old_md5,
            old_size,
        };
        if sc.entry.removed_or_trashed {
            staged_deleted.push(sc);
        } else {
            staged_alive.push(sc);
        }
    }
    staged_alive.sort_by_key(|sc| !sc.is_dir);
    Ok(Some(Pass1StagedBatch {
        coalesced_len,
        staged_alive,
        staged_deleted,
    }))
}

pub(in crate::engine::incremental) fn report_pass1_progress(
    coord: &SyncCoordinator,
    drive_name: &str,
    trigger_source: &str,
    inc_job_id: Option<&str>,
    raw_len: usize,
    coalesced_len: usize,
) {
    if let Some(jid) = inc_job_id {
        coord.update_job_progress(
            jid,
            format!("正在处理 {} 条归并变更...", coalesced_len),
            0,
            Some(coalesced_len),
        );
    }
    coord.emit_log(
        "INFO",
        trigger_source,
        format!(
            "网盘 '{}' 收到 {} 条变更（归并后 {} 条），开始两阶段路径解析...",
            drive_name, raw_len, coalesced_len
        ),
    );
}
