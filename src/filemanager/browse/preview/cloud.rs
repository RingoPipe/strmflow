use super::helpers::{
    empty_preview_resp, guess_raw_content_type, is_text_previewable, MAX_RAW_BYTES, MAX_TEXT_BYTES,
};
use crate::engine::SyncCoordinator;
use crate::filemanager::rename::classify_media_kind;
use crate::filemanager::types::FmPreviewResp;
use crate::filemanager::{
    ensure_cloud_item_mutable_in_drive, ensure_cloud_node_belongs_to_drive, notify_rclone_paths,
    resolve_drive_writable_pool_or_err, validate_cloud_id,
};
use crate::integrations::RcloneRefreshHint;
use anyhow::{anyhow, bail, Result};
use axum::body::Body;
use futures::StreamExt;

pub(super) async fn preview_cloud_file(
    coord: &SyncCoordinator,
    drive_id: &str,
    item_id: &str,
) -> Result<FmPreviewResp> {
    let drive_id_q = drive_id.trim().to_string();
    let item_id_q = item_id.to_string();
    let (drive, acc, node, full_p) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let clean_id = validate_cloud_id(&item_id_q, "云端文件 ID")?;
            let node = db
                .get_node(&clean_id)?
                .ok_or_else(|| anyhow!("云端文件不存在"))?;
            ensure_cloud_node_belongs_to_drive(&node, &drive.drive_id)?;
            let full_p = db
                .resolve_node_path(&node.id)?
                .unwrap_or_else(|| format!("/{}/{}", drive.drive_name, node.name));
            Ok((drive, acc, node, full_p))
        })
        .await?;
    let (ext, media_kind) = classify_media_kind(&node.name, node.is_dir);

    if media_kind == "image" && ext != ".svg" {
        return Ok(empty_preview_resp(
            node.name, full_p, "image", ext, node.size,
        ));
    }
    if is_text_previewable(&media_kind, &ext) && node.size <= MAX_TEXT_BYTES as i64 {
        let resp = coord
            .download_cloud_file_stream(&drive, &acc, &node.id)
            .await?;
        let mut upstream = resp.bytes_stream();
        let cap = (node.size.max(0) as usize).min(MAX_TEXT_BYTES + 1);
        let mut bytes = Vec::with_capacity(cap);
        while let Some(chunk_res) = upstream.next().await {
            let chunk = chunk_res.map_err(|e| anyhow!("云端预览流中断: {}", e.without_url()))?;
            let remaining = (MAX_TEXT_BYTES + 1).saturating_sub(bytes.len());
            if remaining == 0 {
                break;
            }
            let take = chunk.len().min(remaining);
            bytes.extend_from_slice(&chunk[..take]);
            if bytes.len() > MAX_TEXT_BYTES {
                break;
            }
        }
        let truncated = bytes.len() > MAX_TEXT_BYTES;
        let slice = if truncated {
            &bytes[..MAX_TEXT_BYTES]
        } else {
            &bytes
        };
        let content = String::from_utf8_lossy(slice).to_string();
        let editable = !truncated
            && !coord
                .resolve_drive_write_pool(&drive, &acc, None, false)
                .await
                .0
                .is_empty();
        return Ok(FmPreviewResp {
            name: node.name,
            path: full_p,
            preview_kind: "text".into(),
            ext,
            size: node.size,
            editable,
            content,
            strm_target_exists: None,
            strm_target_note: None,
        });
    }

    Ok(empty_preview_resp(
        node.name, full_p, "binary", ext, node.size,
    ))
}

pub(super) async fn save_cloud_file_content(
    coord: &SyncCoordinator,
    drive_id: &str,
    item_id: &str,
    content: &str,
) -> Result<()> {
    let drive_id_q = drive_id.trim().to_string();
    let item_id_q = item_id.to_string();
    let (drive, acc, node) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let node = ensure_cloud_item_mutable_in_drive(&db, &item_id_q, &drive.drive_id)?;
            if node.is_dir {
                bail!("目标云端节点 '{}' 是目录，无法写入内容", node.id);
            }
            Ok((drive, acc, node))
        })
        .await?;
    let write_pool =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, false, "编辑云端文件").await?;
    let updated = coord
        .gdrive
        .pool()
        .upload_metadata_file_pooled(
            crate::gdrive::PoolCallCtx {
                candidates: &write_pool.accts,
                pool_key: &write_pool.pool_key,
                strategy: write_pool.strategy,
                cooldown_base_secs: write_pool.cooldown_secs,
            },
            crate::gdrive::UploadFileRequest {
                drive_id: &write_pool.drive_id,
                parent_id: &node.parent_id,
                existing_file_id: Some(&node.id),
                file_name: &node.name,
            },
            content.as_bytes(),
        )
        .await?;
    let outcome = coord
        .reconcile_drive_after_cloud_mutation(&drive.drive_id, "FileManagerSaveContent", 1)
        .await?;
    if outcome.should_write_sqlite_fallback() {
        let np_opt = {
            let drive_lock = coord.lock_for_drive(&drive.drive_id);
            let _guard = drive_lock.lock().await;
            coord
                .db
                .run_blocking_write(move |db| {
                    db.upsert_node(&updated)?;
                    db.resolve_node_path(&updated.id)
                })
                .await?
        };
        if let Some(np) = np_opt {
            notify_rclone_paths(
                coord,
                vec![RcloneRefreshHint {
                    path: np,
                    is_dir: false,
                    is_deleted: false,
                }],
            )
            .await;
        }
    }
    Ok(())
}

pub(super) async fn open_cloud_raw_stream(
    coord: &SyncCoordinator,
    drive_id: &str,
    item_id: &str,
) -> Result<(Body, String)> {
    let drive_id_q = drive_id.trim().to_string();
    let item_id_q = item_id.to_string();
    let (drive, acc, node) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let clean_id = validate_cloud_id(&item_id_q, "云端文件 ID")?;
            let node = db
                .get_node(&clean_id)?
                .ok_or_else(|| anyhow!("云端文件不存在"))?;
            ensure_cloud_node_belongs_to_drive(&node, &drive.drive_id)?;
            if node.is_dir {
                bail!("云端目标是文件夹，无法预览原始流");
            }
            Ok((drive, acc, node))
        })
        .await?;
    if node.size > MAX_RAW_BYTES as i64 {
        bail!("云端文件超过 32MB 预览上限");
    }
    let resp = coord
        .download_cloud_file_stream(&drive, &acc, &node.id)
        .await?;
    if resp.content_length().is_some_and(|len| len > MAX_RAW_BYTES) {
        bail!("云端文件超过 32MB 预览上限");
    }
    let upstream = resp.bytes_stream();
    let bounded = futures::stream::try_unfold((upstream, 0u64), |(mut st, mut sent)| async move {
        match st.next().await {
            Some(Ok(chunk)) => {
                sent = sent.saturating_add(chunk.len() as u64);
                if sent > MAX_RAW_BYTES {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "云端文件超过 32MB 预览上限",
                    ));
                }
                Ok(Some((chunk, (st, sent))))
            }
            Some(Err(e)) => Err(std::io::Error::other(e)),
            None => Ok(None),
        }
    });
    Ok((
        Body::from_stream(bounded),
        guess_raw_content_type(&node.name),
    ))
}
