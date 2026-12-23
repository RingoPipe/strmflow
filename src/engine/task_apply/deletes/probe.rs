use super::super::state::TaskApplyPlan;
use crate::models::SyncExecutionStats;
use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};

/// Pure existence check for pre-breaker pruning: only returns `false` when `symlink_metadata`
/// confirms `NotFound`. Permission/ACL/directory errors still return `true` so they cannot
/// shrink `planned_strm_deletes` and bypass the delete circuit breaker.
pub(in super::super) async fn path_exists_or_inaccessible(path: &Path) -> bool {
    !matches!(
        tokio::fs::symlink_metadata(path).await,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound
    )
}

fn probe_deletable_file(path: &Path) -> std::io::Result<bool> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if meta.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::IsADirectory,
            "is a directory",
        ));
    }
    #[cfg(windows)]
    {
        std::fs::OpenOptions::new().write(true).open(path)?;
    }
    Ok(true)
}

pub(in super::super) async fn probe_pending_file_deletes(
    plan: &mut TaskApplyPlan,
    stats: &mut SyncExecutionStats,
) -> Result<()> {
    if plan.pending_strm_deletes.is_empty() && plan.pending_meta_deletes.is_empty() {
        return Ok(());
    }
    let folder_paths: Vec<PathBuf> = plan
        .pending_folder_deletes
        .iter()
        .map(|d| d.local_path.clone())
        .collect();
    let strms = std::mem::take(&mut plan.pending_strm_deletes);
    let metas = std::mem::take(&mut plan.pending_meta_deletes);
    let (kept_strms, kept_metas, errors) = tokio::task::spawn_blocking(move || {
        let mut kept_strms = Vec::with_capacity(strms.len());
        let mut kept_metas = Vec::with_capacity(metas.len());
        let mut errors = Vec::new();
        for item in strms {
            if folder_paths
                .iter()
                .any(|cf| item.local_path.starts_with(cf))
            {
                kept_strms.push(item);
                continue;
            }
            match probe_deletable_file(&item.local_path) {
                Ok(true) => kept_strms.push(item),
                Ok(false) => {}
                Err(e) => {
                    errors.push(format!("删除本地 STRM 失败 {}: {}", item.rel_label, e));
                }
            }
        }
        for item in metas {
            if folder_paths
                .iter()
                .any(|cf| crate::path_utils::path_eq_or_starts_with(&item.local_path, cf))
            {
                kept_metas.push(item);
                continue;
            }
            match probe_deletable_file(&item.local_path) {
                Ok(true) => kept_metas.push(item),
                Ok(false) => {}
                Err(e) => {
                    errors.push(format!("{} {}: {}", item.error_prefix, item.rel_label, e));
                }
            }
        }
        (kept_strms, kept_metas, errors)
    })
    .await
    .map_err(|e| anyhow!("预检本地删除目标任务异常: {}", e))?;

    plan.pending_strm_deletes = kept_strms;
    plan.pending_meta_deletes = kept_metas;
    stats.errors.extend(errors);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn path_exists_or_inaccessible_distinguishes_missing_and_present() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("sample.strm");
        assert!(!path_exists_or_inaccessible(&file).await);

        std::fs::write(&file, "https://example.invalid").unwrap();
        assert!(path_exists_or_inaccessible(&file).await);
    }

    #[test]
    fn probe_deletable_file_handles_missing_file_and_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("missing.strm");
        assert!(!probe_deletable_file(&missing).unwrap());

        let file = tmp.path().join("present.strm");
        std::fs::write(&file, "https://example.invalid").unwrap();
        assert!(probe_deletable_file(&file).unwrap());

        let dir = tmp.path().join("nested_dir");
        std::fs::create_dir(&dir).unwrap();
        let err = probe_deletable_file(&dir).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::IsADirectory);
    }
}
