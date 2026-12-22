use super::super::blocking::{run_blocking_fs, BlockingFsTier};
use super::super::security::{
    collect_allowed_local_roots, path_to_display_slash, resolve_allowed_existing_path_with_roots,
    resolve_allowed_target_path_with_roots,
};
use super::super::types::{FmSyncSelectedReq, FmSyncSelectedResp};
use super::cloud_plan::{plan_strm_and_metadata_ops, SyncPlanInput};
use super::cloud_transfer::{
    emit_sync_notifications, run_pooled_meta_downloads, run_pooled_meta_uploads,
    SyncTransferContext,
};
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::metadata_transfer::{MetaWritePool, MetadataTransferPipeline};
use crate::models::*;
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) fn apply_sync_overrides(task: &mut SyncTask, req: &FmSyncSelectedReq) {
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

async fn load_sync_context(
    coord: &SyncCoordinator,
    req: &FmSyncSelectedReq,
) -> Result<(DriveRecord, GoogleAccount, Option<SyncTask>, String)> {
    let drive_id_q = req.drive_id.trim().to_string();
    let task_id_q = req.task_id.trim().to_string();
    let first_item_id = req.item_ids.first().cloned();
    coord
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
        .await
}

pub(super) fn build_adhoc_sync_task(
    drive: &DriveRecord,
    cfg: &AppConfig,
    output_dir: &str,
) -> SyncTask {
    let d = &cfg.strm_defaults;
    SyncTask {
        id: "fm-adhoc".into(),
        name: "文件管理手动同步".into(),
        enabled: true,
        drive_id: drive.drive_id.clone(),
        cloud_monitor_path: format!("/{}", drive.drive_name),
        cloud_monitor_folder_id: drive.drive_id.clone(),
        local_mount_root: String::new(),
        strm_output_dir: output_dir.to_string(),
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
        max_meta_size_mb: d.default_max_meta_size_mb,
        oversized_meta_approval_enabled: d.default_oversized_meta_approval_enabled,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: d.default_upload_whitelist.clone(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: false,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: d.default_circuit_breaker_enabled,
        max_delete_count: 200,
        max_delete_ratio: 0.15,
        last_run_at: None,
        last_status: String::new(),
    }
}

pub(super) fn resolve_sync_task_and_paths(
    drive: &DriveRecord,
    cfg: &AppConfig,
    maybe_task: Option<SyncTask>,
    first_node_path: &str,
    req: &FmSyncSelectedReq,
) -> Result<(SyncTask, PathBuf, String)> {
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
        let synthetic = build_adhoc_sync_task(drive, cfg, req.output_dir.trim());
        (
            synthetic,
            PathBuf::from(req.output_dir.trim()),
            format!("/{}", drive.drive_name),
        )
    };

    apply_sync_overrides(&mut base_task, req);
    Ok((base_task, out_root, monitor_prefix))
}

async fn validate_sync_local_dirs(
    coord: &SyncCoordinator,
    allowed_roots: Arc<Vec<PathBuf>>,
    out_root_raw: PathBuf,
    base_task: &mut SyncTask,
) -> Result<PathBuf> {
    let coord_init = coord.clone();
    let mount_root_raw = base_task.local_mount_root.clone();
    let need_local_mount = base_task.meta_download_source == MetaDownloadSource::LocalMount
        && !mount_root_raw.trim().is_empty();
    let (out_root, validated_mount) = run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "同步输出目录校验",
        move || -> Result<_> {
            let out_root = resolve_allowed_target_path_with_roots(
                &coord_init,
                &out_root_raw.to_string_lossy(),
                &allowed_roots,
            )?;
            let validated_mount = if need_local_mount {
                let valid_mount = resolve_allowed_existing_path_with_roots(
                    &coord_init,
                    mount_root_raw.trim(),
                    &allowed_roots,
                )?;
                Some(path_to_display_slash(&valid_mount))
            } else {
                None
            };
            Ok((out_root, validated_mount))
        },
    )
    .await?;

    if let Some(valid_mount) = validated_mount {
        base_task.local_mount_root = valid_mount;
    }
    Ok(out_root)
}

async fn reconcile_uploaded_metadata(
    coord: &SyncCoordinator,
    drive_id: &str,
    uploaded_nodes: Vec<CloudNode>,
    out: &mut FmSyncSelectedResp,
) {
    if uploaded_nodes.is_empty() {
        return;
    }
    let should_fallback = match coord
        .reconcile_drive_after_cloud_mutation(
            drive_id,
            "FileManagerSyncSelected",
            uploaded_nodes.len(),
        )
        .await
    {
        Ok(outcome) => outcome.should_write_sqlite_fallback(),
        Err(e) => {
            coord.emit_log(
                "WARN",
                "FileManager",
                format!(
                    "文件管理同步回传 {} 个元数据后同步追平失败: {}",
                    uploaded_nodes.len(),
                    e
                ),
            );
            false
        }
    };
    if !should_fallback {
        return;
    }
    let drive_id_w = drive_id.to_string();
    let db_res = {
        let drive_lock = coord.lock_for_drive(drive_id);
        let _guard = drive_lock.lock().await;
        coord
            .db
            .run_blocking_write(move |db| {
                db.upsert_nodes_batch(&uploaded_nodes)?;
                db.refresh_drive_node_count(&drive_id_w)?;
                Ok(())
            })
            .await
    };
    if let Err(e) = db_res {
        out.errors.push(format!("更新本地目录树失败: {}", e));
    }
}

type SyncCandidatesResult = (Vec<(CloudNode, String)>, Vec<RcloneRefreshHint>);

fn collect_candidates_in_db(
    db: &crate::db::BlockingReadDb,
    item_ids: &[String],
    drive_id: &str,
    drive_name: &str,
    notify_rclone: bool,
) -> Result<SyncCandidatesResult> {
    let mut candidates: Vec<(CloudNode, String)> = Vec::new();
    let mut rclone_hints = Vec::new();
    let mut seen_ids = HashSet::new();
    for id in item_ids {
        let Some(node) = db.get_node(id)? else {
            continue;
        };
        if node.is_dir {
            let folder_full = db
                .resolve_node_path(&node.id)?
                .unwrap_or_else(|| format!("/{}/{}", drive_name, node.name));
            if notify_rclone {
                rclone_hints.push(RcloneRefreshHint {
                    path: folder_full.clone(),
                    is_dir: true,
                    is_deleted: false,
                });
            }
            let sub = db.list_subtree_files_with_rel_path(drive_id, &node.id)?;
            for (child, rel) in sub {
                if !child.is_dir && seen_ids.insert(child.id.clone()) {
                    let full = format!("{}/{}", folder_full.trim_end_matches('/'), rel);
                    candidates.push((child, full));
                }
            }
        } else if seen_ids.insert(node.id.clone()) {
            let full = db.resolve_node_path(&node.id)?.unwrap_or_else(|| {
                format!(
                    "/{}/{}",
                    Database::sanitize_drive_segment(drive_name),
                    Database::sanitize_drive_segment(&node.name)
                )
            });
            if notify_rclone {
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
}

async fn collect_sync_candidates(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    req: &FmSyncSelectedReq,
) -> Result<SyncCandidatesResult> {
    let item_ids_q = req.item_ids.clone();
    let drive_id_q = drive.drive_id.clone();
    let drive_name_q = drive.drive_name.clone();
    let notify_rclone_q = req.notify_rclone;
    coord
        .db
        .run_blocking(move |db| {
            collect_candidates_in_db(
                &db,
                &item_ids_q,
                &drive_id_q,
                &drive_name_q,
                notify_rclone_q,
            )
        })
        .await
}

pub async fn sync_selected_from_cloud(
    coord: &SyncCoordinator,
    req: &FmSyncSelectedReq,
) -> Result<FmSyncSelectedResp> {
    let (drive, acc, maybe_task, first_node_path) = load_sync_context(coord, req).await?;
    let cfg = coord.db.load_config()?;
    let (mut base_task, out_root_raw, monitor_prefix) =
        resolve_sync_task_and_paths(&drive, &cfg, maybe_task, &first_node_path, req)?;

    let allowed_roots = Arc::new(collect_allowed_local_roots(coord).await?);
    let out_root = validate_sync_local_dirs(
        coord,
        Arc::clone(&allowed_roots),
        out_root_raw.clone(),
        &mut base_task,
    )
    .await?;

    let (candidates, rclone_hints) = collect_sync_candidates(coord, &drive, req).await?;
    let (w_accts, w_pkey, w_strat, w_cd) = coord
        .resolve_drive_write_pool(&drive, &acc, None, false)
        .await;
    let write_pool = MetaWritePool {
        accounts: Arc::new(w_accts),
        pool_key: w_pkey,
        strategy: w_strat,
        cooldown_base_secs: w_cd,
    };

    let fs_guard = if !req.dry_run {
        let mut lock_dirs = vec![out_root_raw.clone()];
        if !crate::path_utils::path_eq(&out_root_raw, &out_root) {
            lock_dirs.push(out_root.clone());
        }
        let guard = coord
            .lock_for_strm_dirs_cancellable(&lock_dirs, None)
            .await?;
        let out_root_mkdir = out_root.clone();
        run_blocking_fs(
            coord,
            BlockingFsTier::Interactive,
            "创建同步输出目录",
            move || -> Result<()> {
                crate::path_utils::create_dir_all_inheriting_perms(&out_root_mkdir)?;
                Ok(())
            },
        )
        .await?;
        Some(guard)
    } else {
        None
    };

    let mut plan = plan_strm_and_metadata_ops(SyncPlanInput {
        coord: coord.clone(),
        allowed_roots: Arc::clone(&allowed_roots),
        out_root: out_root.clone(),
        base_task: base_task.clone(),
        drive_name: drive.drive_name.clone(),
        monitor_prefix,
        has_writable_account: !write_pool.accounts.is_empty(),
        dry_run: req.dry_run,
        candidates,
    })
    .await?;

    let transfer_pipeline = MetadataTransferPipeline::new(coord.gdrive.clone(), coord.db.clone());
    let transfer_ctx = SyncTransferContext {
        coord,
        pipeline: &transfer_pipeline,
        drive: &drive,
        acc: &acc,
        base_task: &base_task,
    };
    if !req.dry_run && !plan.pending_dls.is_empty() {
        run_pooled_meta_downloads(
            &transfer_ctx,
            req,
            Arc::clone(&allowed_roots),
            plan.pending_dls,
            &mut plan.out,
            &mut plan.events,
        )
        .await;
    }
    // Release directory locks as soon as local writes finish so reconciliation never nests locks.
    drop(fs_guard);

    if !req.dry_run && !plan.pending_ups.is_empty() {
        let uploaded_nodes =
            run_pooled_meta_uploads(&transfer_ctx, &write_pool, plan.pending_ups, &mut plan.out)
                .await;
        reconcile_uploaded_metadata(coord, &drive.drive_id, uploaded_nodes, &mut plan.out).await;
    }

    emit_sync_notifications(coord, &cfg, req, &rclone_hints, &plan.events, &out_root).await;
    Ok(plan.out)
}
