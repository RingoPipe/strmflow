use super::super::rename::classify_media_kind;
use super::super::security::{
    collect_allowed_local_roots, is_protected_system_path,
    resolve_allowed_existing_path_with_roots, resolve_allowed_target_path_with_roots,
    ACCESS_DENIED_PREFIX,
};
use super::super::types::{FmPreviewQuery, FmPreviewResp, FmSaveContentReq};
use super::super::{
    ensure_cloud_item_mutable_in_drive, ensure_cloud_node_belongs_to_drive, notify_rclone_paths,
    resolve_drive_writable_pool_or_err, validate_cloud_id,
};
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::strm::file_ext_lower;
use anyhow::{anyhow, bail, Result};
use axum::body::{Body, Bytes};
use futures::StreamExt;
use std::path::PathBuf;
use tokio::io::AsyncReadExt;

const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
const MAX_RAW_BYTES: u64 = 32 * 1024 * 1024;
const RAW_STREAM_CHUNK_BYTES: usize = 64 * 1024;

fn is_text_previewable(media_kind: &str, ext: &str) -> bool {
    media_kind == "strm" || media_kind == "text" || media_kind == "subtitle" || ext == ".svg"
}

fn empty_preview_resp(
    name: String,
    path: String,
    preview_kind: &str,
    ext: String,
    size: i64,
) -> FmPreviewResp {
    FmPreviewResp {
        name,
        path,
        preview_kind: preview_kind.into(),
        ext,
        size,
        editable: false,
        content: String::new(),
        strm_target_exists: None,
        strm_target_note: None,
    }
}

async fn check_local_strm_target(
    coord: &SyncCoordinator,
    content: &str,
    allowed_roots: Vec<PathBuf>,
) -> Result<(Option<bool>, Option<String>)> {
    let first = content.lines().next().unwrap_or("").trim().to_string();
    if first.starts_with("http://") || first.starts_with("https://") {
        return Ok((None, Some("云端直链 URL（无需检测本地挂载路径）".into())));
    }
    if first.is_empty() {
        return Ok((Some(false), Some("STRM 内容为空".into())));
    }
    let coord_strm = coord.clone();
    tokio::task::spawn_blocking(move || {
        if resolve_allowed_target_path_with_roots(&coord_strm, &first, &allowed_roots).is_err() {
            return (
                None,
                Some("指向的本地路径不在允许的根目录范围内，已跳过存在性检测".into()),
            );
        }
        let exists =
            resolve_allowed_existing_path_with_roots(&coord_strm, &first, &allowed_roots).is_ok();
        let note = if exists {
            "指向的本地挂载文件存在，可正常播放"
        } else {
            "指向的本地路径当前不存在（请检查 Rclone 挂载或重名目录）"
        };
        (Some(exists), Some(note.into()))
    })
    .await
    .map_err(|e| anyhow!("STRM 目标检测任务异常: {}", e))
}

async fn preview_local_file(coord: &SyncCoordinator, item_id: &str) -> Result<FmPreviewResp> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let allowed_roots_c = allowed_roots.clone();
    let coord_c = coord.clone();
    let item_id_owned = item_id.to_string();
    let (p, name, size, ext, media_kind, path_s) =
        tokio::task::spawn_blocking(move || -> Result<_> {
            let p = resolve_allowed_existing_path_with_roots(
                &coord_c,
                item_id_owned.trim(),
                &allowed_roots_c,
            )?;
            if !p.is_file() {
                bail!("文件 '{}' 不存在或不是普通文件", item_id_owned);
            }
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let size = p.metadata().map(|m| m.len() as i64).unwrap_or(0);
            let (ext, media_kind) = classify_media_kind(&name, false);
            let path_s = p.to_string_lossy().replace('\\', "/");
            Ok((p, name, size, ext, media_kind, path_s))
        })
        .await
        .map_err(|e| anyhow!("本地文件预览校验任务异常: {}", e))??;

    if media_kind == "image" && ext != ".svg" {
        return Ok(empty_preview_resp(name, path_s, "image", ext, size));
    }
    if !is_text_previewable(&media_kind, &ext) {
        return Ok(empty_preview_resp(name, path_s, "binary", ext, size));
    }

    let file = tokio::fs::File::open(&p).await?;
    let mut bytes = Vec::with_capacity((size.max(0) as usize).min(MAX_TEXT_BYTES + 1));
    file.take((MAX_TEXT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .await?;
    let editable = bytes.len() <= MAX_TEXT_BYTES;
    let slice = if bytes.len() > MAX_TEXT_BYTES {
        &bytes[..MAX_TEXT_BYTES]
    } else {
        &bytes
    };
    let content = String::from_utf8_lossy(slice).to_string();
    let (strm_target_exists, strm_target_note) = if media_kind == "strm" {
        check_local_strm_target(coord, &content, allowed_roots).await?
    } else {
        (None, None)
    };
    Ok(FmPreviewResp {
        name,
        path: path_s,
        preview_kind: "text".into(),
        ext,
        size,
        editable,
        content,
        strm_target_exists,
        strm_target_note,
    })
}

async fn preview_cloud_file(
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
        let bytes = coord
            .download_cloud_file_bytes(&drive, &acc, &node.id)
            .await?;
        let content = String::from_utf8_lossy(&bytes).to_string();
        let editable = !coord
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

pub async fn preview_file(coord: &SyncCoordinator, q: &FmPreviewQuery) -> Result<FmPreviewResp> {
    if q.medium == "local" {
        return preview_local_file(coord, &q.item_id).await;
    }
    preview_cloud_file(coord, &q.drive_id, &q.item_id).await
}

async fn save_local_file_content(
    coord: &SyncCoordinator,
    item_id: &str,
    content: &str,
) -> Result<()> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let item_id_owned = item_id.to_string();
    let p = tokio::task::spawn_blocking(move || -> Result<PathBuf> {
        let p =
            resolve_allowed_target_path_with_roots(&coord_c, item_id_owned.trim(), &allowed_roots)?;
        if is_protected_system_path(&p) {
            bail!("{}禁止写入受保护系统路径", ACCESS_DENIED_PREFIX);
        }
        if std::fs::symlink_metadata(&p)
            .map(|m| m.is_dir())
            .unwrap_or(false)
        {
            bail!("目标路径 '{}' 是目录，无法写入内容", item_id_owned);
        }
        Ok(p)
    })
    .await
    .map_err(|e| anyhow!("本地写入路径校验任务异常: {}", e))??;
    tokio::fs::write(&p, content.as_bytes()).await?;
    Ok(())
}

async fn save_cloud_file_content(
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
        .upload_metadata_file_pooled(
            &write_pool.accts,
            &write_pool.pool_key,
            write_pool.strategy,
            write_pool.cooldown_secs,
            &write_pool.drive_id,
            &node.parent_id,
            Some(&node.id),
            &node.name,
            content.as_bytes(),
        )
        .await?;
    let reconciled = coord
        .reconcile_drive_after_cloud_mutation(&drive.drive_id, "FileManagerSaveContent", 1)
        .await?;
    if !reconciled {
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

pub async fn save_file_content(coord: &SyncCoordinator, req: &FmSaveContentReq) -> Result<()> {
    if req.medium == "local" {
        return save_local_file_content(coord, &req.item_id, &req.content).await;
    }
    save_cloud_file_content(coord, &req.drive_id, &req.item_id, &req.content).await
}

fn guess_raw_content_type(name: &str) -> String {
    match file_ext_lower(name).as_str() {
        ".jpg" | ".jpeg" => "image/jpeg",
        ".png" => "image/png",
        ".webp" => "image/webp",
        ".gif" => "image/gif",
        _ => "application/octet-stream",
    }
    .to_string()
}

async fn open_local_raw_stream(coord: &SyncCoordinator, item_id: &str) -> Result<(Body, String)> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let item_id_owned = item_id.to_string();
    let (p, name) = tokio::task::spawn_blocking(move || -> Result<(PathBuf, String)> {
        let p = resolve_allowed_existing_path_with_roots(
            &coord_c,
            item_id_owned.trim(),
            &allowed_roots,
        )?;
        if !p.is_file() {
            bail!("文件不存在或不是普通文件");
        }
        let sz = p.metadata().map(|m| m.len()).unwrap_or(0);
        if sz > MAX_RAW_BYTES {
            bail!("文件超过 32MB 预览上限");
        }
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        Ok((p, name))
    })
    .await
    .map_err(|e| anyhow!("本地原始文件校验任务异常: {}", e))??;

    let file = tokio::fs::File::open(&p).await?;
    let limited = file.take(MAX_RAW_BYTES);
    let stream = futures::stream::try_unfold(limited, |mut reader| async move {
        let mut buf = vec![0u8; RAW_STREAM_CHUNK_BYTES];
        let n = reader.read(&mut buf).await?;
        if n == 0 {
            Ok::<_, std::io::Error>(None)
        } else {
            buf.truncate(n);
            Ok(Some((Bytes::from(buf), reader)))
        }
    });
    Ok((Body::from_stream(stream), guess_raw_content_type(&name)))
}

async fn open_cloud_raw_stream(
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

pub async fn open_raw_stream(
    coord: &SyncCoordinator,
    q: &FmPreviewQuery,
) -> Result<(Body, String)> {
    if q.medium == "local" {
        return open_local_raw_stream(coord, &q.item_id).await;
    }
    open_cloud_raw_stream(coord, &q.drive_id, &q.item_id).await
}
