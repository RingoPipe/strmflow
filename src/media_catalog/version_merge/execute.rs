use super::super::types::{MergeVersionsReq, MergeVersionsResp};
use super::filename::replace_release_group_in_filename;
use super::local_sync::{rename_local_strm_and_paired_meta, resolve_local_dir_for_cloud_file};
use crate::engine::SyncCoordinator;
use crate::filemanager::{rename_item, validate_single_name, FmRenameReq};
use crate::models::DownstreamChangeEvent;
use crate::path_utils::norm_slash_path;
use anyhow::{anyhow, Result};
use std::collections::HashSet;
use std::path::Path;
use std::time::Instant;

pub async fn merge_version_filenames(
    coord: &SyncCoordinator,
    req: &MergeVersionsReq,
) -> Result<MergeVersionsResp> {
    let target = req.target_release_group.trim();
    validate_single_name(target).map_err(|e| anyhow!("目标制作组名称不合法: {}", e))?;
    if req.file_ids.is_empty() {
        return Ok(MergeVersionsResp::default());
    }
    let started = Instant::now();
    let task = coord
        .db
        .get_task(&req.task_id)
        .await?
        .ok_or_else(|| anyhow!("同步任务不存在: {}", req.task_id))?;
    let drive = coord
        .db
        .get_drive(&task.drive_id)
        .await?
        .ok_or_else(|| anyhow!("关联网盘不存在: {}", task.drive_id))?;

    let mut out = MergeVersionsResp::default();
    let mut emby_events = Vec::new();
    let mut seen_ids = HashSet::new();

    for fid in &req.file_ids {
        if coord.is_shutting_down() {
            out.errors
                .push("服务正在关闭，已中止剩余重命名项".to_string());
            break;
        }
        let id = fid.trim();
        if id.is_empty() || !seen_ids.insert(id.to_string()) {
            continue;
        }
        let id_owned = id.to_string();
        let node_and_path = coord
            .db
            .run_blocking(move |db| {
                let node = db.get_node(&id_owned)?;
                let path = if node.is_some() {
                    db.resolve_node_path(&id_owned)?
                } else {
                    None
                };
                Ok((node, path))
            })
            .await?;
        let (Some(node), cloud_path_opt) = node_and_path else {
            out.skipped += 1;
            continue;
        };
        if node.drive_id != drive.drive_id || node.is_dir || node.trashed {
            out.skipped += 1;
            continue;
        }
        let Some(new_name) =
            replace_release_group_in_filename(&node.name, &req.source_release_groups, target)
        else {
            out.skipped += 1;
            continue;
        };

        match rename_item(
            coord,
            &FmRenameReq {
                medium: "gdrive".to_string(),
                drive_id: drive.drive_id.clone(),
                item_id: node.id.clone(),
                new_name: new_name.clone(),
            },
        )
        .await
        {
            Ok(()) => {
                out.renamed_cloud_files += 1;
                if let Some(cloud_path) = cloud_path_opt {
                    if let Some(local_dir) =
                        resolve_local_dir_for_cloud_file(&drive, &task, &cloud_path)
                    {
                        let old_n = node.name.clone();
                        let new_n = new_name.clone();
                        let local_dir_clone = local_dir.clone();
                        let (strms, metas) = tokio::task::spawn_blocking(move || {
                            rename_local_strm_and_paired_meta(&local_dir_clone, &old_n, &new_n)
                        })
                        .await
                        .unwrap_or((0, 0));
                        out.renamed_local_strms += strms;
                        out.renamed_local_meta_files += metas;
                        if req.refresh_emby && (strms > 0 || metas > 0) {
                            let new_stem = Path::new(&new_name)
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or(&new_name);
                            emby_events.push(DownstreamChangeEvent {
                                action: "update".to_string(),
                                media_kind: "strm".to_string(),
                                is_dir: false,
                                cloud_rel_path: cloud_path,
                                local_path: norm_slash_path(
                                    &local_dir
                                        .join(format!("{}.strm", new_stem))
                                        .to_string_lossy(),
                                ),
                                file_size: node.size,
                            });
                        }
                    }
                }
            }
            Err(err) => {
                out.errors.push(format!(
                    "重命名 '{}' -> '{}' 失败: {}",
                    node.name, new_name, err
                ));
            }
        }
    }

    if req.refresh_emby && !emby_events.is_empty() {
        if let Ok(cfg) = coord.db.load_config() {
            let roots = vec![norm_slash_path(&task.strm_output_dir)];
            let logs = coord
                .dispatcher
                .notify_emby_changes(&cfg.emby_servers, &emby_events, &roots)
                .await;
            for line in logs {
                coord.emit_log("INFO", "MediaMigrate", line);
            }
        }
    }
    tracing::info!(
        task_id = %req.task_id,
        target_group = target,
        renamed_cloud = out.renamed_cloud_files,
        renamed_strms = out.renamed_local_strms,
        renamed_meta = out.renamed_local_meta_files,
        skipped = out.skipped,
        errors = out.errors.len(),
        latency_ms = started.elapsed().as_millis() as u64,
        "同源版本命名规范合并完成"
    );
    Ok(out)
}
