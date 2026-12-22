use super::helpers::{parse_single_byte_range, sanitize_passthrough_range};
use super::{FmDownloadStream, DOWNLOAD_CHUNK_BYTES};
use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::{run_blocking_fs, BlockingFsTier};
use crate::filemanager::security::{
    collect_allowed_local_roots, resolve_allowed_existing_path_with_roots,
};
use crate::filemanager::types::FmDownloadQuery;
use crate::filemanager::{ensure_cloud_node_belongs_to_drive, validate_cloud_id};
use anyhow::{anyhow, bail, Result};
use axum::body::{Body, Bytes};
use axum::http::StatusCode;
use futures::StreamExt;
use std::io::SeekFrom;
use std::path::PathBuf;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

pub async fn open_download_stream(
    coord: &SyncCoordinator,
    q: &FmDownloadQuery,
    range_header: Option<&str>,
) -> Result<FmDownloadStream> {
    if q.medium == "local" {
        return open_local_download_stream(coord, q, range_header).await;
    }
    open_cloud_download_stream(coord, q, range_header).await
}

fn local_file_chunk_body(file: tokio::fs::File, stream_len: u64) -> Body {
    let stream = futures::stream::try_unfold((file, stream_len), |(mut reader, rem)| async move {
        if rem == 0 {
            return Ok::<_, std::io::Error>(None);
        }
        let want = (rem as usize).min(DOWNLOAD_CHUNK_BYTES);
        let mut buf = vec![0u8; want];
        let n = reader.read(&mut buf).await?;
        if n == 0 {
            Ok(None)
        } else {
            buf.truncate(n);
            Ok(Some((
                Bytes::from(buf),
                (reader, rem.saturating_sub(n as u64)),
            )))
        }
    });
    Body::from_stream(stream)
}

async fn open_local_download_stream(
    coord: &SyncCoordinator,
    q: &FmDownloadQuery,
    range_header: Option<&str>,
) -> Result<FmDownloadStream> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let item_id_owned = q.item_id.clone();
    let (p, name, size) = run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "本地文件下载校验",
        move || -> Result<(PathBuf, String, u64)> {
            let p = resolve_allowed_existing_path_with_roots(
                &coord_c,
                item_id_owned.trim(),
                &allowed_roots,
            )?;
            if !p.is_file() {
                bail!("目标不存在或不是普通文件（目录请使用打包下载）");
            }
            let size = p.metadata().map(|m| m.len()).unwrap_or(0);
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "download.bin".to_string());
            Ok((p, name, size))
        },
    )
    .await?;

    let mut file = tokio::fs::File::open(&p).await?;
    let byte_range_hdr = range_header
        .map(str::trim)
        .filter(|s| s.starts_with("bytes=") && !s.contains(','));
    if let Some(raw_range) = byte_range_hdr {
        let ctype = mime_guess::from_path(&p)
            .first_or_octet_stream()
            .essence_str()
            .to_string();
        if let Some((start, end)) = parse_single_byte_range(raw_range, size) {
            file.seek(SeekFrom::Start(start)).await?;
            let len = end.saturating_sub(start).saturating_add(1);
            return Ok(FmDownloadStream {
                body: local_file_chunk_body(file, len),
                filename: name,
                content_type: ctype,
                content_length: Some(len),
                status: StatusCode::PARTIAL_CONTENT,
                content_range: Some(format!("bytes {}-{}/{}", start, end, size)),
                accept_ranges: true,
            });
        }
        return Ok(FmDownloadStream {
            body: Body::empty(),
            filename: name,
            content_type: ctype,
            content_length: Some(0),
            status: StatusCode::RANGE_NOT_SATISFIABLE,
            content_range: Some(format!("bytes */{}", size)),
            accept_ranges: true,
        });
    }

    let ctype = mime_guess::from_path(&name)
        .first_or_octet_stream()
        .essence_str()
        .to_string();
    Ok(FmDownloadStream {
        body: local_file_chunk_body(file, size),
        filename: name,
        content_type: ctype,
        content_length: Some(size),
        status: StatusCode::OK,
        content_range: None,
        accept_ranges: true,
    })
}

async fn open_cloud_download_stream(
    coord: &SyncCoordinator,
    q: &FmDownloadQuery,
    range_header: Option<&str>,
) -> Result<FmDownloadStream> {
    let drive_id_q = q.drive_id.trim().to_string();
    let item_id_q = q.item_id.clone();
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
                bail!("云端目标是文件夹，请使用打包下载");
            }
            Ok((drive, acc, node))
        })
        .await?;

    let passthrough_range = range_header.and_then(sanitize_passthrough_range);
    let resp = coord
        .download_cloud_file_stream_range(&drive, &acc, &node.id, passthrough_range)
        .await?;
    let upstream_status = if resp.status() == reqwest::StatusCode::PARTIAL_CONTENT {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    };
    let content_range = resp
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let content_length = resp.content_length().or_else(|| {
        if upstream_status == StatusCode::OK && node.size > 0 {
            Some(node.size as u64)
        } else {
            None
        }
    });
    let upstream = resp.bytes_stream().map(|res| {
        res.map_err(|e| std::io::Error::other(format!("云端下载流中断: {}", e.without_url())))
    });
    let ctype = mime_guess::from_path(&node.name)
        .first_or_octet_stream()
        .essence_str()
        .to_string();
    Ok(FmDownloadStream {
        body: Body::from_stream(upstream),
        filename: node.name,
        content_type: ctype,
        content_length,
        status: upstream_status,
        content_range,
        accept_ranges: true,
    })
}
