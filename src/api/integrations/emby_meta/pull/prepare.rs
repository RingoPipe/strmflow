use super::super::types::{CloudMetaCandidate, CloudMetaCandidateKind, CloudMetaSyncPolicy};
use crate::engine::SyncCoordinator;
use crate::filemanager::{path_to_display_slash, run_blocking_fs, BlockingFsTier};
use crate::job_control::JobControl;
use crate::metadata_transfer::{MetaDownloadItem, MetaDownloadOptions};
use crate::models::{MetaDownloadSource, SyncTask};
use crate::path_confinement::resolve_allowed_existing_path_with_roots_for_data_dir;
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) async fn resolve_validated_local_mount(
    coord: &SyncCoordinator,
    task: &SyncTask,
    mount_root_raw: &str,
    allowed_roots: Arc<Vec<PathBuf>>,
) -> Result<(bool, String)> {
    let raw = if mount_root_raw.trim().is_empty() {
        task.local_mount_root.trim().to_string()
    } else {
        mount_root_raw.trim().to_string()
    };
    if task.meta_download_source != MetaDownloadSource::LocalMount || raw.is_empty() {
        return Ok((false, String::new()));
    }
    let data_dir = coord.db.data_dir().map(Path::to_path_buf);
    let validated = run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "校验本地挂载元数据根目录",
        move || {
            let resolved = resolve_allowed_existing_path_with_roots_for_data_dir(
                data_dir.as_deref(),
                &raw,
                &allowed_roots,
            )?;
            Ok(path_to_display_slash(&resolved))
        },
    )
    .await?;
    Ok((true, validated))
}

pub(super) fn select_pending_downloads(
    candidates: Vec<CloudMetaCandidate>,
    policy: CloudMetaSyncPolicy,
    use_local_mount: bool,
    validated_mount: &str,
) -> Vec<MetaDownloadItem> {
    candidates
        .into_iter()
        .filter(|cand| {
            matches!(
                (policy, cand.kind),
                (
                    CloudMetaSyncPolicy::MissingOnly,
                    CloudMetaCandidateKind::MissingLocal
                ) | (
                    CloudMetaSyncPolicy::Overwrite,
                    CloudMetaCandidateKind::MissingLocal | CloudMetaCandidateKind::DiffLocal
                )
            )
        })
        .map(|cand| MetaDownloadItem {
            node: cand.node,
            full_cp: cand.full_cp,
            rel_path: cand.rel_path,
            dst: cand.dst,
            dst_display: cand.dst_display,
            is_overwrite: cand.kind == CloudMetaCandidateKind::DiffLocal,
            use_local_mount,
            local_mount_root: validated_mount.to_string(),
        })
        .collect()
}

pub(super) fn build_pull_download_options(
    coord: &SyncCoordinator,
    drive_id: String,
    concurrency: usize,
    allowed_roots: Arc<Vec<PathBuf>>,
) -> MetaDownloadOptions {
    let data_dir = coord.db.data_dir().map(Path::to_path_buf);
    let coord_rl = coord.clone();
    MetaDownloadOptions {
        drive_id,
        concurrency,
        control: Some(Arc::new(JobControl::new())),
        stream_to_path: true,
        local_mount_resolver: Some(Arc::new(move |raw_src: &Path| {
            resolve_allowed_existing_path_with_roots_for_data_dir(
                data_dir.as_deref(),
                &raw_src.to_string_lossy(),
                &allowed_roots,
            )
        })),
        on_rate_limit_backoff: Some(Arc::new(move |prev, next| {
            coord_rl.emit_log(
                "WARN",
                "EmbyForceRefresh",
                format!(
                    "网盘元数据预拉取检测到连续 429 限流，自动降速：{} → {} 并发",
                    prev, next
                ),
            );
        })),
        on_progress: None,
    }
}
