use super::super::blocking::{run_blocking_fs, BlockingFsTier};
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

async fn preview_local_file(coord: &SyncCoordinator, item_id: &str) -> Result<FmPreviewResp> {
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
            let path_s = p.to_string_lossy().replace('\\', "/");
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::{CloudNode, DriveRecord, GoogleAccount, GoogleAuthType, RcloneTarget};
    use axum::{
        extract::Path,
        routing::{get, patch, post},
        Json, Router,
    };
    use chrono::Utc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[tokio::test]
    async fn test_save_cloud_file_content_preserves_tokenized_single_writer_and_updates_untokenized(
    ) {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("fm_preview_fallback.db")).unwrap();
        let rclone_hits = Arc::new(AtomicUsize::new(0));
        let rclone_hits_c = Arc::clone(&rclone_hits);
        let cas_seq = Arc::new(AtomicUsize::new(0));
        let cas_seq_c = Arc::clone(&cas_seq);
        let db_c = db.clone();

        let app = Router::new()
            .route(
                "/upload/drive/v3/files/:id",
                patch(|Path(id): Path<String>| async move {
                    Json(serde_json::json!({
                        "id": id,
                        "name": "movie.nfo",
                        "mimeType": "text/plain",
                        "parents": ["drv_prev"],
                        "size": "42",
                        "md5Checksum": "md5_updated",
                        "modifiedTime": "2026-01-02T00:00:00Z",
                        "trashed": false
                    }))
                }),
            )
            .route(
                "/drive/v3/changes",
                get(move || {
                    let cas_seq = Arc::clone(&cas_seq_c);
                    let db = db_c.clone();
                    async move {
                        let seq = cas_seq.fetch_add(1, Ordering::SeqCst) + 1;
                        let bumped = format!("tok_prev_race_{}", seq);
                        let _ = db.refresh_drive_stats_and_token("drv_prev", &bumped).await;
                        Json(serde_json::json!({
                            "newStartPageToken": format!("tok_prev_next_{}", seq),
                            "changes": [{
                                "fileId": "f_cas",
                                "removed": false,
                                "file": {
                                    "id": "f_cas",
                                    "name": "Cas.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": ["drv_prev"],
                                    "size": "1024",
                                    "md5Checksum": "md5_cas",
                                    "modifiedTime": "2026-01-01T00:00:00Z",
                                    "trashed": false
                                }
                            }]
                        }))
                    }
                }),
            )
            .route(
                "/vfs/refresh",
                post(move || {
                    let hits = Arc::clone(&rclone_hits_c);
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        Json(serde_json::json!({ "result": {} }))
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let acc = GoogleAccount {
            id: "acc_prev".into(),
            name: "PrevAcc".into(),
            email: "prev@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        };
        db.upsert_account(&acc).await.unwrap();
        db.upsert_drive(&DriveRecord {
            drive_id: "drv_prev".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "PrevDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_prev_1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 1,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        })
        .await
        .unwrap();
        db.upsert_node(&CloudNode {
            id: "nfo_1".into(),
            drive_id: "drv_prev".into(),
            parent_id: "drv_prev".into(),
            name: "movie.nfo".into(),
            mime_type: "text/plain".into(),
            is_dir: false,
            size: 10,
            md5_checksum: "md5_old".into(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        })
        .await
        .unwrap();

        let mut cfg = db.load_config().unwrap();
        cfg.rclone_targets.push(RcloneTarget {
            id: "rc_prev".into(),
            name: "RC".into(),
            enabled: true,
            host: base_url.clone(),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 10,
            wait_sync: false,
            regex_mappings: vec![],
            mappings: vec![],
        });
        db.save_config(&cfg).await.unwrap();

        let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
        gdrive.seed_test_access_token(&acc.id, "tok_prev");
        let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

        // Tokenized drive with CAS exhaustion must not fabricate gd_nodes writes.
        save_cloud_file_content(
            &coord,
            "drv_prev",
            "nfo_1",
            "<movie><title>New</title></movie>",
        )
        .await
        .unwrap();

        let untouched = db.get_node("nfo_1").await.unwrap().unwrap();
        assert_eq!(untouched.size, 10);
        assert_eq!(untouched.md5_checksum, "md5_old");
        assert_eq!(rclone_hits.load(Ordering::SeqCst), 0);

        // Untokenized drive runs locked SQLite fallback and Rclone refresh hint.
        let mut drive = db.get_drive("drv_prev").await.unwrap().unwrap();
        drive.start_page_token = String::new();
        db.upsert_drive(&drive).await.unwrap();

        save_cloud_file_content(
            &coord,
            "drv_prev",
            "nfo_1",
            "<movie><title>New</title></movie>",
        )
        .await
        .unwrap();

        let updated = db.get_node("nfo_1").await.unwrap().unwrap();
        assert_eq!(updated.size, 42);
        assert_eq!(updated.md5_checksum, "md5_updated");
        assert!(rclone_hits.load(Ordering::SeqCst) >= 1);

        srv.abort();
        coord.shutdown_log_writer().await;
    }
}
