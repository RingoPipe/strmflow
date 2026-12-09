use super::rename::VIDEO_EXTS;
use super::security::{
    check_symlink_confined_for_data_dir, collect_allowed_local_roots, is_protected_system_path,
    join_rel_path, path_to_display_slash, resolve_allowed_existing_path_with_roots,
    resolve_allowed_existing_path_with_roots_for_data_dir, resolve_allowed_target_path_with_roots,
    resolve_allowed_target_path_with_roots_for_data_dir, ACCESS_DENIED_PREFIX,
};
use super::types::{
    FmCompareMissingItem, FmCompareOrphanItem, FmCompareStrmReq, FmCompareStrmResp,
    FmLocalOrganizeItem, FmLocalOrganizeReq, FmLocalOrganizeResp, FmNotifyRefreshReq, FmOpResult,
    FmSyncSelectedReq, FmSyncSelectedResp,
};
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::metadata::{
    compute_file_md5, evaluate_alive_metadata, is_stream_tech_cache, AliveMetaDecision,
};
use crate::models::*;
use crate::strm::*;
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;
use tokio::sync::Semaphore;
use walkdir::WalkDir;

const META_ORGANIZE_EXTS: &[&str] = &[
    ".nfo", ".jpg", ".jpeg", ".png", ".webp", ".tbn", ".svg", ".ass", ".srt", ".ssa", ".sup",
];
const SHOW_ROOT_META_NAMES: &[&str] = &[
    "tvshow.nfo",
    "poster.jpg",
    "poster.png",
    "fanart.jpg",
    "fanart.png",
    "banner.jpg",
    "clearlogo.png",
    "clearart.png",
    "landscape.jpg",
    "thumb.jpg",
    "folder.jpg",
];

fn apply_sync_overrides(task: &mut SyncTask, req: &FmSyncSelectedReq) {
    if let Some(ref v) = req.local_mount_root {
        if !v.trim().is_empty() {
            task.local_mount_root = v.trim().to_string();
        }
    }
    if let Some(v) = req.strm_mode {
        task.strm_mode = v;
    }
    if let Some(v) = req.cloud_link_type {
        task.cloud_link_type = v;
    }
    if let Some(ref v) = req.cloud_base_url {
        task.cloud_base_url = v.trim().to_string();
    }
    if let Some(ref v) = req.cloud_url_suffix {
        task.cloud_url_suffix = v.trim().to_string();
    }
    if let Some(ref v) = req.strm_strip_prefix {
        task.strm_strip_prefix = v.trim().to_string();
    }
    if let Some(ref v) = req.strm_exts {
        task.strm_exts = v.trim().to_string();
    }
    if let Some(v) = req.min_video_size_mb {
        task.min_video_size_mb = v;
    }
    if let Some(ref v) = req.exclude_keywords {
        task.exclude_keywords = v.trim().to_string();
    }
    if let Some(v) = req.skip_bdmv_fragments {
        task.skip_bdmv_fragments = v;
    }
    if let Some(v) = req.force_overwrite_strm {
        task.force_overwrite_strm = v;
    }
    if let Some(v) = req.download_missing_meta {
        task.download_missing_meta = v;
    }
    if let Some(v) = req.meta_download_source {
        task.meta_download_source = v;
    }
    if let Some(ref v) = req.meta_exts {
        task.meta_exts = v.trim().to_string();
    }
    if let Some(v) = req.conflict_policy {
        task.conflict_policy = v;
    }
    if let Some(ref v) = req.upload_meta_whitelist {
        task.upload_meta_whitelist = v.trim().to_string();
    }
}

pub async fn sync_selected_from_cloud(
    coord: &SyncCoordinator,
    req: &FmSyncSelectedReq,
) -> Result<FmSyncSelectedResp> {
    let drive_id_q = req.drive_id.trim().to_string();
    let task_id_q = req.task_id.trim().to_string();
    let first_item_id = req.item_ids.first().cloned();
    let (drive, acc, maybe_task, first_node_path) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let maybe_task = if !task_id_q.is_empty() {
                Some(
                    db.get_task(&task_id_q)?
                        .ok_or_else(|| anyhow!("同步任务不存在"))?,
                )
            } else {
                None
            };
            let first_node_path = first_item_id
                .as_deref()
                .and_then(|id| db.resolve_node_path(id).ok().flatten())
                .unwrap_or_default();
            Ok((drive, acc, maybe_task, first_node_path))
        })
        .await?;
    let cfg = coord.db.load_config()?;

    let (mut base_task, out_root, monitor_prefix) = if let Some(t) = maybe_task {
        let mappings = t.effective_mappings();
        // Pick mapping whose cloud_path best matches the first selected node, or fallback to first mapping
        let chosen = mappings
            .iter()
            .find(|m| {
                let pfx =
                    SyncCoordinator::normalize_monitor_prefix(&drive.drive_name, &m.cloud_path);
                !first_node_path.is_empty()
                    && (first_node_path == pfx || first_node_path.starts_with(&format!("{}/", pfx)))
            })
            .cloned()
            .unwrap_or_else(|| mappings.into_iter().next().unwrap());
        let root = if !req.output_dir.trim().is_empty() {
            PathBuf::from(req.output_dir.trim())
        } else {
            SyncCoordinator::resolve_mapping_strm_root(
                Path::new(&t.strm_output_dir),
                &chosen.strm_sub_dir,
            )
        };
        let mut scoped = t.clone();
        scoped.local_mount_root =
            SyncCoordinator::resolve_mapping_mount_root(&t, &drive.drive_name, &chosen);
        let prefix =
            SyncCoordinator::normalize_monitor_prefix(&drive.drive_name, &chosen.cloud_path);
        (scoped, root, prefix)
    } else {
        if req.output_dir.trim().is_empty() {
            bail!("请选择关联同步任务或填写本地输出目录");
        }
        let d = &cfg.strm_defaults;
        let synthetic = SyncTask {
            id: "fm-adhoc".into(),
            name: "文件管理手动同步".into(),
            enabled: true,
            drive_id: drive.drive_id.clone(),
            cloud_monitor_path: format!("/{}", drive.drive_name),
            cloud_monitor_folder_id: drive.drive_id.clone(),
            local_mount_root: String::new(),
            strm_output_dir: req.output_dir.trim().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 0,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: d.default_strm_mode,
            cloud_link_type: d.default_cloud_link_type,
            cloud_base_url: d.default_cloud_base_url.clone(),
            cloud_url_suffix: d.default_cloud_url_suffix.clone(),
            strm_strip_prefix: String::new(),
            strm_exts: d.default_strm_exts.clone(),
            min_video_size_mb: d.default_min_video_size_mb,
            exclude_keywords: d.default_exclude_keywords.clone(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: true,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: d.default_meta_exts.clone(),
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: d.default_upload_whitelist.clone(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: String::new(),
        };
        (
            synthetic,
            PathBuf::from(req.output_dir.trim()),
            format!("/{}", drive.drive_name),
        )
    };

    apply_sync_overrides(&mut base_task, req);

    let allowed_roots = Arc::new(collect_allowed_local_roots(coord).await?);
    let allowed_roots_init = Arc::clone(&allowed_roots);
    let coord_init = coord.clone();
    let out_root_raw = out_root;
    let mount_root_raw = base_task.local_mount_root.clone();
    let need_local_mount = base_task.meta_download_source == MetaDownloadSource::LocalMount
        && !mount_root_raw.trim().is_empty();
    let dry_run = req.dry_run;
    let (out_root, validated_mount) = tokio::task::spawn_blocking(move || -> Result<_> {
        let out_root = resolve_allowed_target_path_with_roots(
            &coord_init,
            &out_root_raw.to_string_lossy(),
            &allowed_roots_init,
        )?;
        let validated_mount = if need_local_mount {
            let valid_mount = resolve_allowed_existing_path_with_roots(
                &coord_init,
                mount_root_raw.trim(),
                &allowed_roots_init,
            )?;
            Some(path_to_display_slash(&valid_mount))
        } else {
            None
        };
        if !dry_run {
            std::fs::create_dir_all(&out_root)?;
        }
        Ok((out_root, validated_mount))
    })
    .await
    .map_err(|e| anyhow!("同步输出目录校验任务异常: {}", e))??;
    if let Some(valid_mount) = validated_mount {
        base_task.local_mount_root = valid_mount;
    }

    let strm_exts = parse_ext_set(&base_task.strm_exts);
    let meta_exts = parse_ext_set(&base_task.meta_exts);
    let upload_exts = parse_ext_set(&base_task.upload_meta_whitelist);
    let exclude_kw = parse_keywords(&base_task.exclude_keywords);
    let min_bytes = (base_task.min_video_size_mb as i64) * 1024 * 1024;

    // Collect candidate (CloudNode, full_cloud_path) in one batched DB read
    let item_ids_q = req.item_ids.clone();
    let drive_id_q = drive.drive_id.clone();
    let drive_name_q = drive.drive_name.clone();
    let notify_rclone_q = req.notify_rclone;
    let (candidates, rclone_hints) = coord
        .db
        .run_blocking(move |db| {
            let mut candidates: Vec<(CloudNode, String)> = Vec::new();
            let mut rclone_hints = Vec::new();
            let mut seen_ids = HashSet::new();
            for id in &item_ids_q {
                let Some(node) = db.get_node(id)? else {
                    continue;
                };
                if node.is_dir {
                    let folder_full = db
                        .resolve_node_path(&node.id)?
                        .unwrap_or_else(|| format!("/{}/{}", drive_name_q, node.name));
                    if notify_rclone_q {
                        rclone_hints.push(RcloneRefreshHint {
                            path: folder_full.clone(),
                            is_dir: true,
                            is_deleted: false,
                        });
                    }
                    let sub = db.list_subtree_files_with_rel_path(&drive_id_q, &node.id)?;
                    for (child, rel) in sub {
                        if !child.is_dir && seen_ids.insert(child.id.clone()) {
                            candidates.push((
                                child,
                                format!("{}/{}", folder_full.trim_end_matches('/'), rel),
                            ));
                        }
                    }
                } else if seen_ids.insert(node.id.clone()) {
                    let full = db.resolve_node_path(&node.id)?.unwrap_or_else(|| {
                        format!(
                            "/{}/{}",
                            Database::sanitize_drive_segment(&drive_name_q),
                            Database::sanitize_drive_segment(&node.name)
                        )
                    });
                    if notify_rclone_q {
                        rclone_hints.push(RcloneRefreshHint {
                            path: full.clone(),
                            is_dir: false,
                            is_deleted: false,
                        });
                    }
                    candidates.push((node, full));
                }
            }
            Ok((candidates, rclone_hints))
        })
        .await?;

    struct FmPendingDl {
        node: CloudNode,
        full_cp: String,
        rel: String,
        dst: PathBuf,
        dst_display: String,
        is_overwrite: bool,
        use_local_mount: bool,
        local_mount_root: String,
    }
    struct FmPendingUp {
        node: CloudNode,
        rel: String,
        dst: PathBuf,
    }

    let coord_scan = coord.clone();
    let allowed_roots_scan = Arc::clone(&allowed_roots);
    let out_root_scan = out_root.clone();
    let base_task_scan = base_task.clone();
    let drive_name_scan = drive.drive_name.clone();
    let acc_read_only_lock = acc.read_only_lock;
    let (mut out, mut events, pending_dls, pending_ups) =
        tokio::task::spawn_blocking(move || -> Result<_> {
            let mut out = FmSyncSelectedResp {
                dry_run,
                output_dir: path_to_display_slash(&out_root_scan),
                succeeded: 0,
                failed: 0,
                strm_created: 0,
                strm_updated: 0,
                meta_downloaded: 0,
                meta_uploaded: 0,
                skipped: 0,
                messages: Vec::new(),
                errors: Vec::new(),
            };
            let mut events = Vec::new();
            let mut pending_dls: Vec<FmPendingDl> = Vec::new();
            let mut pending_ups: Vec<FmPendingUp> = Vec::new();

            for (node, full_cp) in candidates {
                let rel = SyncCoordinator::strip_monitor_scope(&full_cp, &monitor_prefix)
                    .unwrap_or_else(|| {
                        full_cp
                            .trim_start_matches(&format!("/{}/", drive_name_scan))
                            .trim_start_matches('/')
                            .to_string()
                    });

                if is_excluded_by_keywords(&rel, &exclude_kw) {
                    out.skipped += 1;
                    continue;
                }
                if base_task_scan.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&rel) {
                    out.skipped += 1;
                    continue;
                }

                let ext = file_ext_lower(&node.name);

                // 1. Video -> STRM
                if strm_exts.contains(&ext) {
                    if node.size > 0 && node.size < min_bytes {
                        out.skipped += 1;
                        continue;
                    }
                    let sp = match target_strm_file_path(&out_root_scan, &rel).and_then(|p| {
                        resolve_allowed_target_path_with_roots(
                            &coord_scan,
                            &p.to_string_lossy(),
                            &allowed_roots_scan,
                        )
                    }) {
                        Ok(p) => p,
                        Err(e) => {
                            tracing::warn!(
                                rel = %rel,
                                error = %e,
                                "Skipping unsafe STRM path during fm sync_selected"
                            );
                            out.failed += 1;
                            out.errors.push(format!("{}: {}", rel, e));
                            continue;
                        }
                    };
                    let sp_display = path_to_display_slash(&sp);
                    let link = build_strm_content(&base_task_scan, &full_cp, &rel);
                    match write_strm_if_changed(
                        &sp,
                        &link,
                        base_task_scan.force_overwrite_strm,
                        dry_run,
                    ) {
                        Ok(StrmWriteOutcome::Created) => {
                            out.strm_created += 1;
                            out.succeeded += 1;
                            if out.messages.len() < 150 {
                                out.messages
                                    .push(format!("[+STRM] {}\n↳ 写入内容：{}", sp_display, link));
                            }
                            events.push(DownstreamChangeEvent {
                                action: "create".into(),
                                media_kind: "strm".into(),
                                is_dir: false,
                                cloud_rel_path: full_cp,
                                local_path: sp.to_string_lossy().to_string(),
                                file_size: node.size,
                            });
                        }
                        Ok(StrmWriteOutcome::Updated) => {
                            out.strm_updated += 1;
                            out.succeeded += 1;
                            if out.messages.len() < 150 {
                                out.messages
                                    .push(format!("[~STRM] {}\n↳ 写入内容：{}", sp_display, link));
                            }
                            events.push(DownstreamChangeEvent {
                                action: "create".into(),
                                media_kind: "strm".into(),
                                is_dir: false,
                                cloud_rel_path: full_cp,
                                local_path: sp.to_string_lossy().to_string(),
                                file_size: node.size,
                            });
                        }
                        Ok(StrmWriteOutcome::Unchanged) => {
                            out.skipped += 1;
                            if dry_run && out.messages.len() < 30 {
                                out.messages.push(format!(
                                    "[=已一致] {}\n↳ 写入内容：{}",
                                    sp_display, link
                                ));
                            }
                        }
                        Err(e) => {
                            out.failed += 1;
                            out.errors.push(format!("{}: {}", sp_display, e));
                        }
                    }
                    continue;
                }

                // 2. Metadata -> Download / Overwrite / Upload based on policy
                if meta_exts.contains(&ext) {
                    let dst = match join_rel_path(&out_root_scan, &rel).and_then(|p| {
                        resolve_allowed_target_path_with_roots(
                            &coord_scan,
                            &p.to_string_lossy(),
                            &allowed_roots_scan,
                        )
                    }) {
                        Ok(p) => p,
                        Err(e) => {
                            tracing::warn!(
                                rel = %rel,
                                error = %e,
                                "Skipping unsafe metadata path during fm sync_selected"
                            );
                            out.failed += 1;
                            out.errors.push(format!("{}: {}", rel, e));
                            continue;
                        }
                    };
                    let local_exists = dst.exists();
                    let same_content = if local_exists {
                        if !node.md5_checksum.is_empty() {
                            compute_file_md5(&dst)
                                .map(|m| m.eq_ignore_ascii_case(&node.md5_checksum))
                                .unwrap_or(false)
                        } else {
                            dst.metadata().map(|m| m.len() as i64).unwrap_or(-1) == node.size
                        }
                    } else {
                        false
                    };
                    let local_mtime = dst
                        .metadata()
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    let can_upload = !acc_read_only_lock
                        && upload_exts.contains(&ext)
                        && !is_stream_tech_cache(&node.name);

                    let dec = evaluate_alive_metadata(
                        &base_task_scan,
                        true,
                        local_exists,
                        same_content,
                        node.modified_time,
                        local_mtime,
                        false,
                        can_upload,
                    );

                    match dec {
                        AliveMetaDecision::DownloadFromCloud
                        | AliveMetaDecision::OverwriteLocalFromCloud => {
                            let is_overwrite = dec == AliveMetaDecision::OverwriteLocalFromCloud;
                            let dst_display = path_to_display_slash(&dst);
                            if dry_run {
                                out.meta_downloaded += 1;
                                out.succeeded += 1;
                                if out.messages.len() < 150 {
                                    out.messages.push(format!(
                                        "[{}元数据] {}",
                                        if is_overwrite { "~" } else { "+" },
                                        dst_display
                                    ));
                                }
                                continue;
                            }
                            let use_local_mount = base_task_scan.meta_download_source
                                == MetaDownloadSource::LocalMount
                                && !base_task_scan.local_mount_root.trim().is_empty();
                            pending_dls.push(FmPendingDl {
                                node,
                                full_cp,
                                rel,
                                dst,
                                dst_display,
                                is_overwrite,
                                use_local_mount,
                                local_mount_root: base_task_scan.local_mount_root.clone(),
                            });
                        }
                        AliveMetaDecision::UploadOverwriteToCloud => {
                            if dry_run {
                                out.meta_uploaded += 1;
                                out.succeeded += 1;
                                if out.messages.len() < 150 {
                                    out.messages.push(format!("[↑回传元数据] {}", rel));
                                }
                                continue;
                            }
                            pending_ups.push(FmPendingUp { node, rel, dst });
                        }
                        AliveMetaDecision::NoOp
                        | AliveMetaDecision::UploadNewToCloud
                        | AliveMetaDecision::DeleteLocal => {
                            out.skipped += 1;
                        }
                    }
                }
            }
            Ok((out, events, pending_dls, pending_ups))
        })
        .await
        .map_err(|e| anyhow!("同步扫描与 STRM 写入任务异常: {}", e))??;

    // Concurrent SA-pooled metadata downloads for selected items
    if !req.dry_run && !pending_dls.is_empty() {
        let (read_accts, read_pkey, read_strat, _pc, read_cd) =
            coord.resolve_drive_read_pool(&drive, &acc).await;
        let read_projects = crate::gdrive::count_distinct_projects(&read_accts);
        let desired_conc = req.concurrency.filter(|c| *c > 0).unwrap_or_else(|| {
            let (cfg, cap) = if !req.task_id.trim().is_empty() {
                (base_task.num_threads, base_task.meta_download_cap)
            } else {
                (0, 0)
            };
            SyncCoordinator::resolve_meta_download_streams(
                cfg,
                read_accts.len(),
                read_projects,
                cap,
                false,
                pending_dls.len(),
            )
        });
        let eff_conc = desired_conc.max(1).min(pending_dls.len());
        let sem = Arc::new(Semaphore::new(eff_conc));
        let read_accts = Arc::new(read_accts);
        let mut handles = Vec::with_capacity(pending_dls.len());

        for item in pending_dls {
            let permit = sem.clone().acquire_owned().await?;
            let coord_c = coord.clone();
            let roots_c = Arc::clone(&allowed_roots);
            let hub = coord.gdrive.clone();
            let accts = read_accts.clone();
            let pkey = read_pkey.clone();
            let did = drive.drive_id.clone();
            handles.push(tokio::spawn(async move {
                let _permit = permit;
                let res: Result<()> = async {
                    if item.use_local_mount {
                        let raw_src = join_rel_path(Path::new(&item.local_mount_root), &item.rel)?;
                        let dst = item.dst.clone();
                        tokio::task::spawn_blocking(move || -> Result<()> {
                            let src = resolve_allowed_existing_path_with_roots(
                                &coord_c,
                                &raw_src.to_string_lossy(),
                                &roots_c,
                            )?;
                            if let Some(parent) = dst.parent() {
                                std::fs::create_dir_all(parent)?;
                            }
                            std::fs::copy(&src, &dst)?;
                            Ok(())
                        })
                        .await
                        .map_err(|e| anyhow!("元数据本地复制任务异常: {}", e))??;
                    } else {
                        hub.download_file_to_path_pooled(
                            &accts,
                            &pkey,
                            read_strat,
                            read_cd,
                            &did,
                            &item.node.id,
                            &item.dst,
                        )
                        .await?;
                    }
                    Ok(())
                }
                .await;
                (item, res)
            }));
        }

        for h in handles {
            if let Ok((item, write_res)) = h.await {
                match write_res {
                    Ok(()) => {
                        out.meta_downloaded += 1;
                        out.succeeded += 1;
                        if out.messages.len() < 150 {
                            out.messages.push(format!(
                                "[{}元数据] {}",
                                if item.is_overwrite { "~" } else { "+" },
                                item.dst_display
                            ));
                        }
                        events.push(DownstreamChangeEvent {
                            action: if item.is_overwrite {
                                "update_meta".into()
                            } else {
                                "create".into()
                            },
                            media_kind: "metadata".into(),
                            is_dir: false,
                            cloud_rel_path: item.full_cp,
                            local_path: item.dst.to_string_lossy().to_string(),
                            file_size: item.node.size,
                        });
                    }
                    Err(e) => {
                        out.failed += 1;
                        out.errors.push(format!("元数据 {}: {}", item.rel, e));
                    }
                }
            }
        }
    }

    // Gentle concurrent metadata uploads for selected items
    if !req.dry_run && !pending_ups.is_empty() {
        let (w_accts, w_pkey, w_strat, w_cd) = coord
            .resolve_drive_write_pool(&drive, &acc, None, false)
            .await;
        if w_accts.is_empty() {
            for item in pending_ups {
                out.failed += 1;
                out.errors.push(format!(
                    "回传 {}: 无可用可写账号（请检查只读锁或共享盘写权限）",
                    item.rel
                ));
            }
        } else {
            let up_conc = SyncCoordinator::resolve_meta_upload_streams(
                base_task.meta_upload_streams,
                w_accts.len(),
                base_task.meta_upload_cap,
                pending_ups.len(),
            );
            let sem = Arc::new(Semaphore::new(up_conc));
            let w_accts = Arc::new(w_accts);
            let mut handles = Vec::with_capacity(pending_ups.len());
            for item in pending_ups {
                let permit = sem.clone().acquire_owned().await?;
                let hub = coord.gdrive.clone();
                let db = coord.db.clone();
                let accts = w_accts.clone();
                let pkey = w_pkey.clone();
                handles.push(tokio::spawn(async move {
                    let _permit = permit;
                    match hub
                        .upload_file_resumable_pooled(
                            &accts,
                            &pkey,
                            w_strat,
                            w_cd,
                            &item.node.drive_id,
                            &item.node.parent_id,
                            Some(&item.node.id),
                            &item.node.name,
                            &item.dst,
                        )
                        .await
                    {
                        Ok(updated) => {
                            let _ = db
                                .run_blocking_write(move |db| {
                                    let _ =
                                        db.record_self_upload(&updated.id, &updated.md5_checksum);
                                    let _ = db.upsert_node(&updated);
                                    Ok(())
                                })
                                .await;
                            (item.rel, Ok(()))
                        }
                        Err(e) => (item.rel, Err(format!("回传: {}", e))),
                    }
                }));
            }
            for h in handles {
                if let Ok((rel, res)) = h.await {
                    match res {
                        Ok(()) => {
                            out.meta_uploaded += 1;
                            out.succeeded += 1;
                            if out.messages.len() < 150 {
                                out.messages.push(format!("[↑回传元数据] {}", rel));
                            }
                        }
                        Err(e) => {
                            out.failed += 1;
                            out.errors.push(format!("{} {}", rel, e));
                        }
                    }
                }
            }
        }
    }

    if !req.dry_run && req.notify_rclone && !rclone_hints.is_empty() {
        let rc_logs = coord
            .dispatcher
            .notify_rclone(
                &cfg.rclone_shared_mappings,
                &cfg.rclone_targets,
                &rclone_hints,
                false,
            )
            .await;
        for msg in rc_logs {
            coord.emit_log("INFO", "Rclone", msg);
        }
    }

    if !req.dry_run && req.notify_emby && !events.is_empty() {
        let emby_logs = coord
            .dispatcher
            .notify_emby_changes(
                &cfg.emby_servers,
                &events,
                &[out_root.to_string_lossy().to_string()],
            )
            .await;
        for msg in emby_logs {
            coord.emit_log("INFO", "Emby", msg);
        }
    }

    Ok(out)
}

pub async fn compare_cloud_vs_local_strm(
    coord: &SyncCoordinator,
    req: &FmCompareStrmReq,
) -> Result<FmCompareStrmResp> {
    let drive_id_q = req.drive_id.trim().to_string();
    let folder_id_q = req.folder_id.trim().to_string();
    let task_id_q = req.task_id.trim().to_string();
    let (drive, cloud_path, maybe_task, sub) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let fid = if folder_id_q.is_empty() {
                drive.drive_id.clone()
            } else {
                folder_id_q
            };
            let cloud_path = if fid == drive.drive_id {
                format!("/{}", drive.drive_name)
            } else {
                db.resolve_node_path(&fid)?
                    .unwrap_or_else(|| format!("/{}", drive.drive_name))
            };
            let maybe_task = if !task_id_q.is_empty() {
                Some(
                    db.get_task(&task_id_q)?
                        .ok_or_else(|| anyhow!("同步任务不存在"))?,
                )
            } else {
                None
            };
            let sub = db.list_subtree_files_with_rel_path(&drive.drive_id, &fid)?;
            Ok((drive, cloud_path, maybe_task, sub))
        })
        .await?;

    let (local_strm_dir, strm_exts, min_bytes) = if let Some(t) = maybe_task {
        let m = t.effective_mappings().into_iter().next().unwrap();
        let base_strm = SyncCoordinator::resolve_mapping_strm_root(
            Path::new(&t.strm_output_dir),
            &m.strm_sub_dir,
        );
        let monitor_prefix =
            SyncCoordinator::normalize_monitor_prefix(&drive.drive_name, &m.cloud_path);
        let sub_dir =
            if let Some(rel) = SyncCoordinator::strip_monitor_scope(&cloud_path, &monitor_prefix) {
                base_strm.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR))
            } else {
                base_strm
            };
        (
            sub_dir,
            parse_ext_set(&t.strm_exts),
            (t.min_video_size_mb as i64) * 1024 * 1024,
        )
    } else {
        if req.local_strm_dir.trim().is_empty() {
            bail!("请选择关联同步任务或填写本地 STRM 目录");
        }
        let d = &coord.db.load_config()?.strm_defaults;
        (
            PathBuf::from(req.local_strm_dir.trim()),
            parse_ext_set(&d.default_strm_exts),
            (d.default_min_video_size_mb as i64) * 1024 * 1024,
        )
    };

    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let data_dir = coord.db.data_dir().map(Path::to_path_buf);
    tokio::task::spawn_blocking(move || {
        let local_strm_dir = resolve_allowed_target_path_with_roots_for_data_dir(
            data_dir.as_deref(),
            &local_strm_dir.to_string_lossy(),
            &allowed_roots,
        )?;
        let mut expected_rel_strms: HashSet<String> = HashSet::new();
        let mut missing_local: Vec<FmCompareMissingItem> = Vec::new();
        let mut matched_count = 0usize;

        for (node, rel_path) in sub {
            if node.is_dir {
                continue;
            }
            let ext = file_ext_lower(&node.name);
            if !strm_exts.contains(&ext) {
                continue;
            }
            if node.size > 0 && node.size < min_bytes {
                continue;
            }
            let sp = match target_strm_file_path(&local_strm_dir, &rel_path) {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(
                        rel = %rel_path,
                        error = %e,
                        "Skipping unsafe STRM path during folder compare"
                    );
                    continue;
                }
            };
            let strm_rel = sp
                .strip_prefix(&local_strm_dir)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| rel_path.clone());
            if !expected_rel_strms.insert(strm_rel) {
                continue;
            }
            if sp.exists() {
                matched_count += 1;
            } else if missing_local.len() < 500 {
                missing_local.push(FmCompareMissingItem {
                    node_id: node.id,
                    rel_path,
                    size: node.size,
                });
            }
        }

        let mut orphan_local: Vec<FmCompareOrphanItem> = Vec::new();
        if local_strm_dir.exists() {
            for entry in WalkDir::new(&local_strm_dir)
                .follow_links(false)
                .into_iter()
                .flatten()
            {
                let p = entry.path();
                if check_symlink_confined_for_data_dir(data_dir.as_deref(), p, &allowed_roots)
                    .is_err()
                {
                    continue;
                }
                if !entry.file_type().is_file() {
                    continue;
                }
                if file_ext_lower(&entry.file_name().to_string_lossy()) != ".strm" {
                    continue;
                }
                if let Ok(rel) = p.strip_prefix(&local_strm_dir) {
                    let rel_s = rel.to_string_lossy().replace('\\', "/");
                    if !expected_rel_strms.contains(&rel_s) && orphan_local.len() < 500 {
                        orphan_local.push(FmCompareOrphanItem {
                            local_path: p.to_string_lossy().replace('\\', "/"),
                            rel_path: rel_s,
                        });
                    }
                }
            }
        }

        Ok(FmCompareStrmResp {
            cloud_path,
            local_strm_dir: path_to_display_slash(&local_strm_dir),
            matched_count,
            missing_local,
            orphan_local,
        })
    })
    .await
    .map_err(|e| anyhow!("compare strm task failed: {}", e))?
}

pub async fn notify_refresh_paths(
    coord: &SyncCoordinator,
    req: &FmNotifyRefreshReq,
) -> Result<FmOpResult> {
    let cfg = coord.db.load_config()?;
    let mut out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    if req.paths.is_empty() {
        return Ok(out);
    }

    let drive_prefix = if req.medium == "gdrive" && !req.drive_id.trim().is_empty() {
        coord
            .db
            .get_drive(req.drive_id.trim())
            .await?
            .map(|d| format!("/{}", d.drive_name.trim_matches('/')))
    } else {
        None
    };

    let normalized_paths: Vec<String> = req
        .paths
        .iter()
        .map(|raw| {
            let p = raw.trim().replace('\\', "/");
            if let Some(ref prefix) = drive_prefix {
                if p == *prefix || p.starts_with(&format!("{}/", prefix)) {
                    p
                } else {
                    let rel = p.trim_start_matches('/');
                    if rel.is_empty() {
                        prefix.clone()
                    } else {
                        format!("{}/{}", prefix, rel)
                    }
                }
            } else {
                p
            }
        })
        .collect();

    if req.refresh_rclone {
        let hints: Vec<RcloneRefreshHint> = normalized_paths
            .iter()
            .map(|p| RcloneRefreshHint {
                path: p.clone(),
                is_dir: true,
                is_deleted: false,
            })
            .collect();
        let logs = coord
            .dispatcher
            .notify_rclone(
                &cfg.rclone_shared_mappings,
                &cfg.rclone_targets,
                &hints,
                true,
            )
            .await;
        for m in logs {
            coord.emit_log("INFO", "Rclone", m.clone());
            out.messages.push(m);
            out.succeeded += 1;
        }
    }

    if req.refresh_emby {
        if req.medium == "gdrive" {
            let note = "云端路径直接通知 Emby 依赖「媒体服务器」中的路径映射；若未映射，建议切换到对应本地 STRM 目录触发刷新。".to_string();
            coord.emit_log("WARN", "Emby", note.clone());
            out.messages.push(note);
        }
        let events: Vec<DownstreamChangeEvent> = normalized_paths
            .iter()
            .map(|p| DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "folder".into(),
                is_dir: true,
                cloud_rel_path: p.clone(),
                local_path: p.clone(),
                file_size: 0,
            })
            .collect();
        let logs = coord
            .dispatcher
            .notify_emby_changes(&cfg.emby_servers, &events, &[])
            .await;
        for m in logs {
            coord.emit_log("INFO", "Emby", m.clone());
            out.messages.push(m);
            out.succeeded += 1;
        }
    }

    Ok(out)
}

pub async fn organize_local_dir(
    coord: &SyncCoordinator,
    req: &FmLocalOrganizeReq,
) -> Result<FmLocalOrganizeResp> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let data_dir = coord.db.data_dir().map(Path::to_path_buf);
    let root_path = req.root_path.clone();
    let dry_run = req.dry_run;
    let clean_zero_files = req.clean_zero_files;
    let clean_orphan_metas = req.clean_orphan_metas;
    let clean_empty_dirs = req.clean_empty_dirs;

    tokio::task::spawn_blocking(move || {
        let root = resolve_allowed_existing_path_with_roots_for_data_dir(
            data_dir.as_deref(),
            root_path.trim(),
            &allowed_roots,
        )?;
        if is_protected_system_path(&root) {
            bail!("{}禁止对系统根目录执行整理", ACCESS_DENIED_PREFIX);
        }
        if !root.is_dir() {
            bail!("本地目录 '{}' 不是目录", root_path);
        }

        let mut resp = FmLocalOrganizeResp {
            root_path: path_to_display_slash(&root),
            dry_run,
            empty_dirs: 0,
            orphan_metas: 0,
            zero_files: 0,
            deleted_total: 0,
            items: Vec::new(),
            errors: Vec::new(),
        };

        // Index which directories (and their ancestors) contain at least one video or .strm file
        let mut dirs_with_media: HashSet<PathBuf> = HashSet::new();
        let mut dirs_with_descendant_media: HashSet<PathBuf> = HashSet::new();
        let mut all_files: Vec<PathBuf> = Vec::new();
        let mut all_dirs: Vec<PathBuf> = Vec::new();

        for entry in WalkDir::new(&root)
            .follow_links(false)
            .into_iter()
            .flatten()
        {
            let p = entry.path().to_path_buf();
            if let Err(e) =
                check_symlink_confined_for_data_dir(data_dir.as_deref(), &p, &allowed_roots)
            {
                resp.errors.push(e.to_string());
                continue;
            }
            if entry.path_is_symlink() {
                // Never follow or delete symlinks during local organize
                continue;
            }
            if entry.file_type().is_dir() {
                if p != root {
                    all_dirs.push(p);
                }
            } else if entry.file_type().is_file() {
                let fname = entry.file_name().to_string_lossy();
                let ext = file_ext_lower(&fname);
                if ext == ".strm" || VIDEO_EXTS.contains(&ext.as_str()) {
                    if let Some(parent) = p.parent() {
                        dirs_with_media.insert(parent.to_path_buf());
                        let mut cur = parent.to_path_buf();
                        while cur.starts_with(&root) {
                            dirs_with_descendant_media.insert(cur.clone());
                            match cur.parent() {
                                Some(pp) if pp != cur => cur = pp.to_path_buf(),
                                _ => break,
                            }
                        }
                    }
                }
                all_files.push(p);
            }
        }

        let mut deleted_paths: HashSet<PathBuf> = HashSet::new();

        // 1. 0-byte files
        if clean_zero_files {
            for f in &all_files {
                if std::fs::symlink_metadata(f)
                    .map(|m| !m.file_type().is_symlink() && m.len() == 0)
                    .unwrap_or(false)
                {
                    resp.zero_files += 1;
                    if !dry_run {
                        match std::fs::remove_file(f) {
                            Ok(_) => {
                                resp.deleted_total += 1;
                                deleted_paths.insert(f.clone());
                            }
                            Err(e) => resp.errors.push(format!("{}: {}", f.display(), e)),
                        }
                    } else {
                        deleted_paths.insert(f.clone());
                    }
                    if resp.items.len() < 300 {
                        resp.items.push(FmLocalOrganizeItem {
                            kind: "zero_file".into(),
                            path: f.to_string_lossy().replace('\\', "/"),
                            detail: "0 字节空文件".into(),
                        });
                    }
                }
            }
        }

        // 2. Orphan metadata files (NFO/images/subtitles in folders with no video/STRM)
        if clean_orphan_metas {
            for f in &all_files {
                if deleted_paths.contains(f) {
                    continue;
                }
                let fname = f
                    .file_name()
                    .map(|n| n.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                let ext = file_ext_lower(&fname);
                if !META_ORGANIZE_EXTS.contains(&ext.as_str()) {
                    continue;
                }
                let Some(parent) = f.parent() else { continue };
                if dirs_with_media.contains(parent) {
                    continue;
                }
                // Protect show-root metadata if any child Season folder still has media
                if SHOW_ROOT_META_NAMES.contains(&fname.as_str())
                    && dirs_with_descendant_media.contains(parent)
                {
                    continue;
                }
                resp.orphan_metas += 1;
                if !dry_run {
                    match std::fs::remove_file(f) {
                        Ok(_) => {
                            resp.deleted_total += 1;
                            deleted_paths.insert(f.clone());
                        }
                        Err(e) => resp.errors.push(format!("{}: {}", f.display(), e)),
                    }
                } else {
                    deleted_paths.insert(f.clone());
                }
                if resp.items.len() < 300 {
                    resp.items.push(FmLocalOrganizeItem {
                        kind: "orphan_meta".into(),
                        path: f.to_string_lossy().replace('\\', "/"),
                        detail: "所在目录无对应视频或 STRM".into(),
                    });
                }
            }
        }

        // 3. Bottom-up empty directories
        if clean_empty_dirs {
            all_dirs.sort_by(|a, b| b.components().count().cmp(&a.components().count()));
            for d in all_dirs {
                let is_empty_after = if dry_run {
                    std::fs::read_dir(&d)
                        .map(|rd| rd.flatten().all(|e| deleted_paths.contains(&e.path())))
                        .unwrap_or(false)
                } else {
                    std::fs::read_dir(&d)
                        .map(|mut rd| rd.next().is_none())
                        .unwrap_or(false)
                };
                if is_empty_after {
                    resp.empty_dirs += 1;
                    if !dry_run {
                        match std::fs::remove_dir(&d) {
                            Ok(_) => {
                                resp.deleted_total += 1;
                                deleted_paths.insert(d.clone());
                            }
                            Err(e) => resp.errors.push(format!("{}: {}", d.display(), e)),
                        }
                    } else {
                        deleted_paths.insert(d.clone());
                    }
                    if resp.items.len() < 300 {
                        resp.items.push(FmLocalOrganizeItem {
                            kind: "empty_dir".into(),
                            path: d.to_string_lossy().replace('\\', "/"),
                            detail: "空文件夹".into(),
                        });
                    }
                }
            }
        }

        Ok(resp)
    })
    .await
    .map_err(|e| anyhow!("organize local dir task failed: {}", e))?
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;

    #[tokio::test]
    async fn test_local_organize_dry_run_and_execute_protects_show_root_meta() {
        let tmp =
            std::env::temp_dir().join(format!("strmflow_fm_org_{}", uuid::Uuid::new_v4().simple()));
        let db_path = tmp.join("data").join("test.db");
        let media_root = tmp.join("media");
        let show = media_root.join("ShowA");
        let s1 = show.join("Season 1");
        let dead = media_root.join("DeadShow");
        let empty = media_root.join("EmptyFolder").join("SubEmpty");
        std::fs::create_dir_all(&s1).unwrap();
        std::fs::create_dir_all(&dead).unwrap();
        std::fs::create_dir_all(&empty).unwrap();

        let db = Database::open(&db_path).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "root-org".into(),
            name: "Media".into(),
            path: media_root.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.unwrap();
        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);

        // Surviving media + show root poster (must be kept!)
        std::fs::write(s1.join("E01.strm"), "/mnt/ShowA/S01E01.mkv").unwrap();
        std::fs::write(show.join("tvshow.nfo"), "<tvshow/>").unwrap();
        // Orphan metadata in dead show (should be cleaned)
        std::fs::write(dead.join("E01.nfo"), "<episode/>").unwrap();
        // 0-byte empty file (should be cleaned)
        std::fs::write(media_root.join("broken.tmp"), b"").unwrap();

        let dry = organize_local_dir(
            &coord,
            &FmLocalOrganizeReq {
                root_path: media_root.to_string_lossy().to_string(),
                dry_run: true,
                clean_empty_dirs: true,
                clean_orphan_metas: true,
                clean_zero_files: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(dry.zero_files, 1);
        assert_eq!(dry.orphan_metas, 1);
        assert_eq!(dry.empty_dirs, 3); // SubEmpty, EmptyFolder, DeadShow (becomes empty after E01.nfo removed)
        assert!(dead.join("E01.nfo").exists());

        let exec = organize_local_dir(
            &coord,
            &FmLocalOrganizeReq {
                root_path: media_root.to_string_lossy().to_string(),
                dry_run: false,
                clean_empty_dirs: true,
                clean_orphan_metas: true,
                clean_zero_files: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(exec.deleted_total, 5);
        assert!(show.join("tvshow.nfo").exists());
        assert!(s1.join("E01.strm").exists());
        assert!(!dead.exists());
        assert!(!media_root.join("EmptyFolder").exists());
        assert!(!media_root.join("broken.tmp").exists());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn test_fm_sync_selected_dry_run_and_meta_conflict_policy() {
        let tmp = std::env::temp_dir().join(format!(
            "strmflow_fm_sync_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let db_path = tmp.join("data").join("test.db");
        let mount_dir = tmp.join("mount");
        let out_dir = tmp.join("out");
        std::fs::create_dir_all(mount_dir.join("ShowA")).unwrap();
        std::fs::create_dir_all(out_dir.join("ShowA")).unwrap();

        // Mount source metadata & existing local metadata with different content & size
        std::fs::write(mount_dir.join("ShowA/E01.nfo"), "<cloud-new-nfo-v2/>").unwrap();
        std::fs::write(out_dir.join("ShowA/E01.nfo"), "<local-old/>").unwrap();

        let db = Database::open(&db_path).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "root-mount".into(),
            name: "Mount".into(),
            path: mount_dir.to_string_lossy().to_string(),
        });
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "root-out".into(),
            name: "Out".into(),
            path: out_dir.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.unwrap();
        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

        db.upsert_account(&GoogleAccount {
            id: "acc1".into(),
            name: "test".into(),
            email: "t@example.com".into(),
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
            created_at: chrono::Utc::now(),
        })
        .await
        .unwrap();
        db.upsert_drive(&DriveRecord {
            drive_id: "drv1".into(),
            account_id: "acc1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "anime".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 3,
        })
        .await
        .unwrap();
        db.upsert_node(&CloudNode {
            id: "dir-show".into(),
            drive_id: "drv1".into(),
            parent_id: "drv1".into(),
            name: "ShowA".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        })
        .await
        .unwrap();
        db.upsert_node(&CloudNode {
            id: "vid-1".into(),
            drive_id: "drv1".into(),
            parent_id: "dir-show".into(),
            name: "E01.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 200 * 1024 * 1024,
            md5_checksum: String::new(),
            modified_time: 2000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        })
        .await
        .unwrap();
        db.upsert_node(&CloudNode {
            id: "nfo-1".into(),
            drive_id: "drv1".into(),
            parent_id: "dir-show".into(),
            name: "E01.nfo".into(),
            mime_type: "text/xml".into(),
            is_dir: false,
            size: 19,
            md5_checksum: String::new(),
            modified_time: 2000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        })
        .await
        .unwrap();

        // 1) Dry-run with CloudOverwrite must NOT touch disk
        let dry = sync_selected_from_cloud(
            &coord,
            &FmSyncSelectedReq {
                drive_id: "drv1".into(),
                item_ids: vec!["dir-show".into()],
                task_id: String::new(),
                output_dir: out_dir.to_string_lossy().to_string(),
                local_mount_root: Some(mount_dir.to_string_lossy().to_string()),
                dry_run: true,
                strm_mode: Some(StrmMode::Local),
                cloud_link_type: None,
                cloud_base_url: None,
                cloud_url_suffix: None,
                strm_strip_prefix: None,
                strm_exts: Some(".mkv".into()),
                min_video_size_mb: Some(10),
                exclude_keywords: None,
                skip_bdmv_fragments: Some(true),
                force_overwrite_strm: Some(false),
                download_missing_meta: Some(true),
                meta_download_source: Some(MetaDownloadSource::LocalMount),
                meta_exts: Some(".nfo".into()),
                conflict_policy: Some(MetaConflictPolicy::CloudOverwrite),
                upload_meta_whitelist: None,
                notify_emby: false,
                notify_rclone: false,
                concurrency: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(dry.strm_created, 1);
        assert_eq!(dry.meta_downloaded, 1);
        assert!(!out_dir.join("ShowA/E01.strm").exists());
        assert_eq!(
            std::fs::read_to_string(out_dir.join("ShowA/E01.nfo")).unwrap(),
            "<local-old/>"
        );

        // 2) Real run with KeepLocal creates STRM but preserves local NFO
        let keep_res = sync_selected_from_cloud(
            &coord,
            &FmSyncSelectedReq {
                drive_id: "drv1".into(),
                item_ids: vec!["dir-show".into()],
                task_id: String::new(),
                output_dir: out_dir.to_string_lossy().to_string(),
                local_mount_root: Some(mount_dir.to_string_lossy().to_string()),
                dry_run: false,
                strm_mode: Some(StrmMode::Local),
                cloud_link_type: None,
                cloud_base_url: None,
                cloud_url_suffix: None,
                strm_strip_prefix: None,
                strm_exts: Some(".mkv".into()),
                min_video_size_mb: Some(10),
                exclude_keywords: None,
                skip_bdmv_fragments: Some(true),
                force_overwrite_strm: Some(false),
                download_missing_meta: Some(true),
                meta_download_source: Some(MetaDownloadSource::LocalMount),
                meta_exts: Some(".nfo".into()),
                conflict_policy: Some(MetaConflictPolicy::KeepLocal),
                upload_meta_whitelist: None,
                notify_emby: false,
                notify_rclone: false,
                concurrency: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(keep_res.strm_created, 1);
        assert_eq!(keep_res.meta_downloaded, 0);
        assert!(out_dir.join("ShowA/E01.strm").exists());
        assert_eq!(
            std::fs::read_to_string(out_dir.join("ShowA/E01.nfo")).unwrap(),
            "<local-old/>"
        );

        // 3) Real run with CloudOverwrite overwrites local NFO from mount
        let ov_res = sync_selected_from_cloud(
            &coord,
            &FmSyncSelectedReq {
                drive_id: "drv1".into(),
                item_ids: vec!["dir-show".into()],
                task_id: String::new(),
                output_dir: out_dir.to_string_lossy().to_string(),
                local_mount_root: Some(mount_dir.to_string_lossy().to_string()),
                dry_run: false,
                strm_mode: Some(StrmMode::Local),
                cloud_link_type: None,
                cloud_base_url: None,
                cloud_url_suffix: None,
                strm_strip_prefix: None,
                strm_exts: Some(".mkv".into()),
                min_video_size_mb: Some(10),
                exclude_keywords: None,
                skip_bdmv_fragments: Some(true),
                force_overwrite_strm: Some(false),
                download_missing_meta: Some(true),
                meta_download_source: Some(MetaDownloadSource::LocalMount),
                meta_exts: Some(".nfo".into()),
                conflict_policy: Some(MetaConflictPolicy::CloudOverwrite),
                upload_meta_whitelist: None,
                notify_emby: false,
                notify_rclone: false,
                concurrency: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(ov_res.meta_downloaded, 1);
        assert_eq!(
            std::fs::read_to_string(out_dir.join("ShowA/E01.nfo")).unwrap(),
            "<cloud-new-nfo-v2/>"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn test_fm_sync_and_transfer_items_contain_traversal_drive_nodes() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let strm_parent = tmp.path().join("strm_out");
        let strm_sub = strm_parent.join("sub");
        let dl_parent = tmp.path().join("dl_out");
        let dl_sub = dl_parent.join("sub");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&strm_sub).unwrap();
        std::fs::create_dir_all(&dl_sub).unwrap();

        let db = Database::open(&data_dir.join("fm_sec.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-strm".into(),
            name: "StrmSub".into(),
            path: strm_sub.to_string_lossy().to_string(),
        });
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-dl".into(),
            name: "DlSub".into(),
            path: dl_sub.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.unwrap();
        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

        let acc = GoogleAccount {
            id: "acc-sec".into(),
            name: "SecAcc".into(),
            email: "sec@local".into(),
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
            created_at: chrono::Utc::now(),
        };
        db.upsert_account(&acc).await.unwrap();

        let drive = DriveRecord {
            drive_id: "drv-sec".into(),
            account_id: "acc-sec".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "SecDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 3,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        db.upsert_drive(&drive).await.unwrap();

        let nodes = vec![
            CloudNode {
                id: "node-bs".into(),
                drive_id: "drv-sec".into(),
                parent_id: "drv-sec".into(),
                name: r"..\canary_escape_bs.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 50 * 1024 * 1024,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "dir-dd".into(),
                drive_id: "drv-sec".into(),
                parent_id: "drv-sec".into(),
                name: "..".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "node-dd".into(),
                drive_id: "drv-sec".into(),
                parent_id: "dir-dd".into(),
                name: "canary_escape_dd.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 50 * 1024 * 1024,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ];
        db.replace_drive_tree(&drive, &nodes).await.unwrap();

        // 1) sync_selected must never write outside strm_out/sub
        let sync_res = sync_selected_from_cloud(
            &coord,
            &FmSyncSelectedReq {
                drive_id: "drv-sec".into(),
                item_ids: vec!["node-bs".into(), "node-dd".into()],
                task_id: String::new(),
                output_dir: strm_sub.to_string_lossy().to_string(),
                local_mount_root: None,
                dry_run: false,
                strm_mode: Some(StrmMode::Local),
                cloud_link_type: None,
                cloud_base_url: None,
                cloud_url_suffix: None,
                strm_strip_prefix: None,
                strm_exts: Some(".mkv".into()),
                min_video_size_mb: Some(0),
                exclude_keywords: None,
                skip_bdmv_fragments: Some(true),
                force_overwrite_strm: Some(false),
                download_missing_meta: Some(false),
                meta_download_source: None,
                meta_exts: Some(".nfo".into()),
                conflict_policy: None,
                upload_meta_whitelist: None,
                notify_emby: false,
                notify_rclone: false,
                concurrency: None,
            },
        )
        .await
        .unwrap();

        assert!(
            !strm_parent.join("canary_escape_bs.strm").exists(),
            "backslash traversal must not escape strm_out/sub"
        );
        assert!(
            !strm_parent.join("canary_escape_dd.strm").exists(),
            "dotdot folder traversal must not escape strm_out/sub"
        );
        assert_eq!(sync_res.strm_created, 2);
        assert!(strm_sub.join("..\u{FF3C}canary_escape_bs.strm").exists());
        assert!(strm_sub
            .join("\u{FF0E}\u{FF0E}")
            .join("canary_escape_dd.strm")
            .exists());

        // 2) transfer_items with a symlink trap inside dl_sub must reject and increment failed
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside = tmp.path().join("outside_dl");
            std::fs::create_dir_all(&outside).unwrap();
            symlink(&outside, dl_sub.join("\u{FF0E}\u{FF0E}")).unwrap();

            let xfer = transfer_items(
                &coord,
                &FmTransferReq {
                    src_medium: "gdrive".into(),
                    src_drive_id: "drv-sec".into(),
                    dst_medium: "local".into(),
                    dst_drive_id: String::new(),
                    dst_folder_id: String::new(),
                    dst_path: dl_sub.to_string_lossy().to_string(),
                    item_ids: vec!["dir-dd".into()],
                    delete_source: false,
                },
                false,
            )
            .await
            .unwrap();
            assert!(
                xfer.failed >= 1,
                "transfer_items must reject symlink escape and increment failed"
            );
            assert!(
                !outside.join("canary_escape_dd.mkv").exists(),
                "transfer_items must never write outside dst_dir"
            );
            assert!(!dl_parent.join("canary_escape_dd.mkv").exists());
        }
    }
}
