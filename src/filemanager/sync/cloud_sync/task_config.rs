use crate::engine::SyncCoordinator;
use crate::filemanager::types::FmSyncSelectedReq;
use crate::models::{
    AppConfig, DriveRecord, MetaConflictPolicy, MetaDownloadSource, MetaLocalOnlyPolicy, SyncTask,
};
use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};

pub(in crate::filemanager::sync) fn apply_sync_overrides(
    task: &mut SyncTask,
    req: &FmSyncSelectedReq,
) {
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

pub(in crate::filemanager::sync) fn build_adhoc_sync_task(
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

pub(in crate::filemanager::sync) fn resolve_sync_task_and_paths(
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
            .or_else(|| mappings.into_iter().next())
            .ok_or_else(|| anyhow!("同步任务缺少有效的目录映射"))?;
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
