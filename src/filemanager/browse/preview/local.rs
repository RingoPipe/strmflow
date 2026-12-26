use super::helpers::{
    empty_preview_resp, guess_raw_content_type, is_text_previewable, MAX_RAW_BYTES, MAX_TEXT_BYTES,
    RAW_STREAM_CHUNK_BYTES,
};
use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::{run_blocking_fs, BlockingFsTier};
use crate::filemanager::rename::classify_media_kind;
use crate::filemanager::security::{
    collect_allowed_local_roots, is_protected_system_path, path_to_display_slash,
    resolve_allowed_existing_path_with_roots, resolve_allowed_target_path_with_roots,
    ACCESS_DENIED_PREFIX,
};
use crate::filemanager::types::FmPreviewResp;
use anyhow::{bail, Result};
use axum::body::{Body, Bytes};
use std::path::PathBuf;
use tokio::io::AsyncReadExt;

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
    run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "STRM 目标检测",
        move || {
            if resolve_allowed_target_path_with_roots(&coord_strm, &first, &allowed_roots).is_err()
            {
                return Ok((
                    None,
                    Some("指向的本地路径不在允许的根目录范围内，已跳过存在性检测".into()),
                ));
            }
            let exists =
                resolve_allowed_existing_path_with_roots(&coord_strm, &first, &allowed_roots)
                    .is_ok();
            let note = if exists {
                "指向的本地挂载文件存在，可正常播放"
            } else {
                "指向的本地路径当前不存在（请检查 Rclone 挂载或重名目录）"
            };
            Ok((Some(exists), Some(note.into())))
        },
    )
    .await
}

pub(super) async fn preview_local_file(
    coord: &SyncCoordinator,
    item_id: &str,
) -> Result<FmPreviewResp> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let allowed_roots_c = allowed_roots.clone();
    let coord_c = coord.clone();
    let item_id_owned = item_id.to_string();
    let (p, name, size, ext, media_kind, path_s) = run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "本地文件预览校验",
        move || -> Result<_> {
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
            let path_s = path_to_display_slash(&p);
            Ok((p, name, size, ext, media_kind, path_s))
        },
    )
    .await?;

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

pub(super) async fn save_local_file_content(
    coord: &SyncCoordinator,
    item_id: &str,
    content: &str,
) -> Result<()> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let item_id_owned = item_id.to_string();
    let content_owned = content.to_string();
    run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "本地写入路径校验",
        move || -> Result<()> {
            let p = resolve_allowed_target_path_with_roots(
                &coord_c,
                item_id_owned.trim(),
                &allowed_roots,
            )?;
            if is_protected_system_path(&p) {
                bail!("{}禁止写入受保护系统路径", ACCESS_DENIED_PREFIX);
            }
            if std::fs::symlink_metadata(&p)
                .map(|m| m.is_dir())
                .unwrap_or(false)
            {
                bail!("目标路径 '{}' 是目录，无法写入内容", item_id_owned);
            }
            crate::path_utils::atomic_write_file_synced(&p, content_owned.as_bytes())?;
            Ok(())
        },
    )
    .await?;
    Ok(())
}

pub(super) async fn open_local_raw_stream(
    coord: &SyncCoordinator,
    item_id: &str,
) -> Result<(Body, String)> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let item_id_owned = item_id.to_string();
    let (p, name) = run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "本地原始文件校验",
        move || -> Result<(PathBuf, String)> {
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
        },
    )
    .await?;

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
