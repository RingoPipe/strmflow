use super::super::state::TaskApplyPlan;
use crate::models::SyncExecutionStats;
use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};

/// Pure existence check for pre-breaker pruning: only returns `false` when `symlink_metadata`
/// confirms `NotFound`. Permission/ACL/directory errors still return `true` so they cannot
/// shrink `planned_strm_deletes` and bypass the delete circuit breaker.
pub(in super::super) async fn path_exists_or_inaccessible(path: &Path) -> bool {
    let io_path = crate::path_utils::to_windows_io_path(path);
    !matches!(
        tokio::fs::symlink_metadata(io_path.as_ref()).await,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound
    )
}

fn probe_deletable_file(path: &Path) -> std::io::Result<bool> {
    let io_path = crate::path_utils::to_windows_io_path(path);
    let meta = match std::fs::symlink_metadata(io_path.as_ref()) {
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
        std::fs::OpenOptions::new()
            .write(true)
            .open(io_path.as_ref())?;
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
                .any(|cf| crate::path_utils::path_eq_or_starts_with(&item.local_path, cf))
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

    #[tokio::test]
    async fn probe_pending_file_deletes_handles_empty_covered_missing_and_obstructed() {
        use super::super::super::state::{
            PendingFolderDelete, PendingMetaDelete, PendingStrmDelete,
        };

        let mut empty_plan = TaskApplyPlan::default();
        let mut empty_stats = SyncExecutionStats::default();
        probe_pending_file_deletes(&mut empty_plan, &mut empty_stats)
            .await
            .unwrap();
        assert!(empty_stats.errors.is_empty());

        let tmp = tempfile::tempdir().unwrap();
        let covered_dir = tmp.path().join("Covered");
        std::fs::create_dir_all(&covered_dir).unwrap();

        let present_strm = tmp.path().join("present.strm");
        std::fs::write(&present_strm, "x").unwrap();
        let missing_strm = tmp.path().join("missing.strm");
        let dir_strm = tmp.path().join("blocked.strm");
        std::fs::create_dir(&dir_strm).unwrap();
        let covered_strm = covered_dir.join("child.strm");

        let present_meta = tmp.path().join("present.nfo");
        std::fs::write(&present_meta, "<nfo/>").unwrap();
        let missing_meta = tmp.path().join("missing.nfo");
        let dir_meta = tmp.path().join("blocked.nfo");
        std::fs::create_dir(&dir_meta).unwrap();
        let covered_meta = covered_dir.join("child.nfo");

        let mut plan = TaskApplyPlan::default();
        plan.pending_folder_deletes.push(PendingFolderDelete {
            local_path: covered_dir.clone(),
            rel_label: "Covered".into(),
            est_strm_count: 1,
            mapping_strm_root: tmp.path().to_path_buf(),
            cloud_full_path: "/Movies/Covered".into(),
        });
        for (p, label) in [
            (present_strm.clone(), "present.strm"),
            (missing_strm, "missing.strm"),
            (dir_strm, "blocked.strm"),
            (covered_strm.clone(), "Covered/child.strm"),
        ] {
            plan.pending_strm_deletes.push(PendingStrmDelete {
                local_path: p,
                rel_label: label.into(),
                mapping_strm_root: tmp.path().to_path_buf(),
                cloud_full_path: format!("/Movies/{label}"),
            });
        }
        for (p, label) in [
            (present_meta.clone(), "present.nfo"),
            (missing_meta, "missing.nfo"),
            (dir_meta, "blocked.nfo"),
            (covered_meta.clone(), "Covered/child.nfo"),
        ] {
            plan.pending_meta_deletes.push(PendingMetaDelete {
                local_path: p,
                rel_label: label.into(),
                error_prefix: "删除本地元数据失败",
                sample_action: None,
                downstream_event: None,
            });
        }

        let mut stats = SyncExecutionStats::default();
        probe_pending_file_deletes(&mut plan, &mut stats)
            .await
            .unwrap();

        let kept_strms: Vec<PathBuf> = plan
            .pending_strm_deletes
            .iter()
            .map(|d| d.local_path.clone())
            .collect();
        assert_eq!(kept_strms, vec![present_strm, covered_strm]);

        let kept_metas: Vec<PathBuf> = plan
            .pending_meta_deletes
            .iter()
            .map(|d| d.local_path.clone())
            .collect();
        assert_eq!(kept_metas, vec![present_meta, covered_meta]);

        assert_eq!(stats.errors.len(), 2);
        assert!(stats.errors.iter().any(|e| e.contains("blocked.strm")));
        assert!(stats.errors.iter().any(|e| e.contains("blocked.nfo")));
    }
}
