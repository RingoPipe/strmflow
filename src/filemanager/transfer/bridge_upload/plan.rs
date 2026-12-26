use super::super::super::blocking::{run_blocking_fs, BlockingFsTier};
use super::super::super::security::{
    collect_allowed_local_roots, is_protected_system_path,
    resolve_allowed_existing_mutation_path_with_roots, ACCESS_DENIED_PREFIX,
};
use crate::engine::SyncCoordinator;
use anyhow::{bail, Result};
use std::path::PathBuf;

pub(super) struct LocalUploadJob {
    pub(super) read_path: PathBuf,
    pub(super) unlink_path: PathBuf,
    pub(super) fname: String,
}

pub(super) async fn plan_local_upload_jobs(
    coord: &SyncCoordinator,
    item_ids: &[String],
    is_move: bool,
) -> Result<(Vec<LocalUploadJob>, usize, Vec<String>)> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_plan = coord.clone();
    let item_ids = item_ids.to_vec();
    run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "上传路径校验",
        move || -> Result<_> {
            let mut upload_jobs: Vec<LocalUploadJob> = Vec::new();
            let mut plan_failed = 0usize;
            let mut plan_errors: Vec<String> = Vec::new();
            for raw in &item_ids {
                let resolved = resolve_allowed_existing_mutation_path_with_roots(
                    &coord_plan,
                    raw.trim(),
                    &allowed_roots,
                )?;
                if is_move && is_protected_system_path(&resolved.entry_path) {
                    bail!("{}禁止移动受保护路径 '{}'", ACCESS_DENIED_PREFIX, raw);
                }
                if resolved.target_path.is_dir() {
                    plan_failed += 1;
                    plan_errors.push(format!(
                        "暂仅支持上传单个或多个文件（跳过目录 '{}'）",
                        resolved.entry_path.display()
                    ));
                    continue;
                }
                let fname = resolved
                    .entry_path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "file".into());
                upload_jobs.push(LocalUploadJob {
                    read_path: resolved.target_path,
                    unlink_path: resolved.entry_path,
                    fname,
                });
            }
            Ok((upload_jobs, plan_failed, plan_errors))
        },
    )
    .await
}
