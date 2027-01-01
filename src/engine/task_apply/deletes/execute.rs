use super::super::state::{
    LocalDeleteConfig, LocalDeleteOutcome, PendingFolderDelete, PendingMetaDelete,
    PendingStrmDelete,
};
use crate::engine::MAX_SAMPLE_ACTIONS;
use crate::metadata::{gc_after_strms_deleted_batch, smart_delete_local_folder_subtree};
use crate::models::DownstreamChangeEvent;
use anyhow::{anyhow, Result};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub(in super::super) async fn run_blocking_local_deletes(
    pending_folder_deletes: Vec<PendingFolderDelete>,
    pending_strm_deletes: Vec<PendingStrmDelete>,
    pending_meta_deletes: Vec<PendingMetaDelete>,
    cfg: LocalDeleteConfig,
) -> Result<LocalDeleteOutcome> {
    tokio::task::spawn_blocking(move || -> Result<LocalDeleteOutcome> {
        let mut out = LocalDeleteOutcome {
            folders_fast_deleted: 0,
            strm_deleted: 0,
            meta_deleted_or_gc: 0,
            sample_actions: Vec::new(),
            events: Vec::new(),
            errors: Vec::new(),
        };
        let covered_folders = delete_pending_folders(&pending_folder_deletes, &cfg, &mut out);
        delete_pending_strms(&pending_strm_deletes, &covered_folders, &cfg, &mut out);
        delete_pending_metas(&pending_meta_deletes, &covered_folders, &cfg, &mut out);
        Ok(out)
    })
    .await
    .map_err(|e| anyhow!("执行本地删除任务异常: {}", e))?
}

fn delete_pending_folders(
    pending_folder_deletes: &[PendingFolderDelete],
    cfg: &LocalDeleteConfig,
    out: &mut LocalDeleteOutcome,
) -> Vec<PathBuf> {
    let mut covered_folders = Vec::new();
    for item in pending_folder_deletes {
        if !crate::path_utils::to_windows_io_path(&item.local_path).exists() {
            continue;
        }
        let f_res = match smart_delete_local_folder_subtree(
            &item.mapping_strm_root,
            &item.local_path,
            &cfg.meta_exts,
            cfg.protect_subs,
            cfg.direct_fastpath,
            cfg.dry_run,
        ) {
            Ok(res) => res,
            Err(e) => {
                out.errors
                    .push(format!("删除本地目录失败 {}: {}", item.rel_label, e));
                continue;
            }
        };
        if f_res.used_direct_fastpath {
            out.folders_fast_deleted = out.folders_fast_deleted.saturating_add(1);
        }
        out.strm_deleted = out.strm_deleted.saturating_add(f_res.deleted_strm_count);
        out.meta_deleted_or_gc = out
            .meta_deleted_or_gc
            .saturating_add(f_res.deleted_meta_count);
        covered_folders.push(item.local_path.clone());
        if out.sample_actions.len() < MAX_SAMPLE_ACTIONS {
            out.sample_actions.push(format!(
                "[-目录] {} (-{} STRM)",
                item.rel_label, f_res.deleted_strm_count
            ));
        }
        out.events.push(DownstreamChangeEvent {
            action: "delete".into(),
            media_kind: "folder".into(),
            is_dir: true,
            cloud_rel_path: item.cloud_full_path.clone(),
            local_path: item.local_path.to_string_lossy().to_string(),
            file_size: 0,
        });
    }
    covered_folders
}

fn delete_pending_strms(
    pending_strm_deletes: &[PendingStrmDelete],
    covered_folders: &[PathBuf],
    cfg: &LocalDeleteConfig,
    out: &mut LocalDeleteOutcome,
) {
    let mut gc_batches_by_root: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    for item in pending_strm_deletes {
        if covered_folders
            .iter()
            .any(|cf| crate::path_utils::path_eq_or_starts_with(&item.local_path, cf))
        {
            continue;
        }
        let io_path = crate::path_utils::to_windows_io_path(&item.local_path);
        if !io_path.exists() {
            continue;
        }
        if !cfg.dry_run {
            match std::fs::remove_file(io_path.as_ref()) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    out.errors
                        .push(format!("删除本地 STRM 失败 {}: {}", item.rel_label, e));
                    continue;
                }
            }
        }
        out.strm_deleted = out.strm_deleted.saturating_add(1);
        if out.sample_actions.len() < MAX_SAMPLE_ACTIONS {
            out.sample_actions
                .push(format!("[-STRM] {}", item.rel_label));
        }
        out.events.push(DownstreamChangeEvent {
            action: "delete".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: item.cloud_full_path.clone(),
            local_path: item.local_path.to_string_lossy().to_string(),
            file_size: 0,
        });
        if cfg.enable_gc {
            gc_batches_by_root
                .entry(item.mapping_strm_root.clone())
                .or_default()
                .push(item.local_path.clone());
        }
    }
    for (m_strm_root, batch_paths) in gc_batches_by_root {
        match gc_after_strms_deleted_batch(
            &m_strm_root,
            &batch_paths,
            cfg.protect_subs,
            cfg.clean_empty,
            cfg.dry_run,
        ) {
            Ok(gc_paths) => {
                out.meta_deleted_or_gc = out.meta_deleted_or_gc.saturating_add(gc_paths.len());
            }
            Err(err) => {
                tracing::warn!(
                    root = %m_strm_root.display(),
                    error = %err,
                    "Failed to GC paired metadata after batch STRM delete"
                );
            }
        }
    }
}

fn delete_pending_metas(
    pending_meta_deletes: &[PendingMetaDelete],
    covered_folders: &[PathBuf],
    cfg: &LocalDeleteConfig,
    out: &mut LocalDeleteOutcome,
) {
    for item in pending_meta_deletes {
        if covered_folders
            .iter()
            .any(|cf| crate::path_utils::path_eq_or_starts_with(&item.local_path, cf))
        {
            continue;
        }
        let io_path = crate::path_utils::to_windows_io_path(&item.local_path);
        if !io_path.exists() {
            continue;
        }
        if !cfg.dry_run {
            match std::fs::remove_file(io_path.as_ref()) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    out.errors
                        .push(format!("{} {}: {}", item.error_prefix, item.rel_label, e));
                    continue;
                }
            }
        }
        out.meta_deleted_or_gc = out.meta_deleted_or_gc.saturating_add(1);
        if let Some(ref action) = item.sample_action {
            if out.sample_actions.len() < MAX_SAMPLE_ACTIONS {
                out.sample_actions.push(action.clone());
            }
        }
        if let Some(ref ev) = item.downstream_event {
            out.events.push(ev.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use tempfile::TempDir;

    #[tokio::test]
    async fn run_blocking_local_deletes_handles_dry_run_and_covered_children() {
        let tmp = TempDir::new().unwrap();
        let strm_root = tmp.path().join("strm");
        let show_dir = strm_root.join("Show");
        std::fs::create_dir_all(&show_dir).unwrap();
        let child_strm = show_dir.join("ep1.strm");
        let child_nfo = show_dir.join("ep1.nfo");
        let standalone_meta = strm_root.join("solo.nfo");
        std::fs::write(&child_strm, "x").unwrap();
        std::fs::write(&child_nfo, "<nfo/>").unwrap();
        std::fs::write(&standalone_meta, "<nfo/>").unwrap();

        let mk_inputs = || {
            (
                vec![PendingFolderDelete {
                    local_path: show_dir.clone(),
                    rel_label: "Show".into(),
                    est_strm_count: 1,
                    mapping_strm_root: strm_root.clone(),
                    cloud_full_path: "/Movies/Show".into(),
                }],
                vec![PendingStrmDelete {
                    local_path: child_strm.clone(),
                    rel_label: "Show/ep1.strm".into(),
                    mapping_strm_root: strm_root.clone(),
                    cloud_full_path: "/Movies/Show/ep1.mkv".into(),
                }],
                vec![
                    PendingMetaDelete {
                        local_path: child_nfo.clone(),
                        rel_label: "Show/ep1.nfo".into(),
                        error_prefix: "err",
                        sample_action: Some("[-元数据] Show/ep1.nfo".into()),
                        downstream_event: None,
                    },
                    PendingMetaDelete {
                        local_path: standalone_meta.clone(),
                        rel_label: "solo.nfo".into(),
                        error_prefix: "err",
                        sample_action: Some("[-元数据] solo.nfo".into()),
                        downstream_event: Some(DownstreamChangeEvent {
                            action: "delete".into(),
                            media_kind: "metadata".into(),
                            is_dir: false,
                            cloud_rel_path: "/Movies/solo.nfo".into(),
                            local_path: standalone_meta.to_string_lossy().to_string(),
                            file_size: 0,
                        }),
                    },
                ],
            )
        };

        let mut meta_exts = HashSet::new();
        meta_exts.insert(".nfo".into());

        // Dry run counts folder + standalone meta without deleting anything on disk.
        let (f, s, m) = mk_inputs();
        let dry_out = run_blocking_local_deletes(
            f,
            s,
            m,
            LocalDeleteConfig {
                meta_exts: meta_exts.clone(),
                protect_subs: false,
                direct_fastpath: true,
                enable_gc: false,
                clean_empty: false,
                dry_run: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(dry_out.strm_deleted, 1);
        assert_eq!(dry_out.meta_deleted_or_gc, 2);
        assert!(show_dir.exists());
        assert!(standalone_meta.exists());

        // Real run deletes folder (covering child strm/nfo) and standalone meta.
        let (f, s, m) = mk_inputs();
        let real_out = run_blocking_local_deletes(
            f,
            s,
            m,
            LocalDeleteConfig {
                meta_exts,
                protect_subs: false,
                direct_fastpath: true,
                enable_gc: false,
                clean_empty: false,
                dry_run: false,
            },
        )
        .await
        .unwrap();
        assert_eq!(real_out.folders_fast_deleted, 1);
        assert_eq!(real_out.strm_deleted, 1);
        assert_eq!(real_out.meta_deleted_or_gc, 2);
        assert!(real_out.errors.is_empty());
        assert!(!show_dir.exists());
        assert!(!standalone_meta.exists());
        assert_eq!(real_out.events.len(), 2);
    }

    #[tokio::test]
    async fn run_blocking_local_deletes_records_errors_and_runs_paired_gc() {
        let tmp = TempDir::new().unwrap();
        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(&strm_root).unwrap();

        let target_strm = strm_root.join("Movie.strm");
        let orphan_nfo = strm_root.join("Movie.nfo");
        std::fs::write(&target_strm, "x").unwrap();
        std::fs::write(&orphan_nfo, "<movie/>").unwrap();

        // Directory obstructions at file delete targets produce remove_file errors.
        let blocked_strm = strm_root.join("Blocked.strm");
        let blocked_meta = strm_root.join("Blocked.nfo");
        std::fs::create_dir(&blocked_strm).unwrap();
        std::fs::create_dir(&blocked_meta).unwrap();

        let out = run_blocking_local_deletes(
            vec![PendingFolderDelete {
                local_path: strm_root.join("MissingDir"),
                rel_label: "MissingDir".into(),
                est_strm_count: 0,
                mapping_strm_root: strm_root.clone(),
                cloud_full_path: "/Movies/MissingDir".into(),
            }],
            vec![
                PendingStrmDelete {
                    local_path: target_strm.clone(),
                    rel_label: "Movie.strm".into(),
                    mapping_strm_root: strm_root.clone(),
                    cloud_full_path: "/Movies/Movie.mkv".into(),
                },
                PendingStrmDelete {
                    local_path: blocked_strm,
                    rel_label: "Blocked.strm".into(),
                    mapping_strm_root: strm_root.clone(),
                    cloud_full_path: "/Movies/Blocked.mkv".into(),
                },
            ],
            vec![PendingMetaDelete {
                local_path: blocked_meta,
                rel_label: "Blocked.nfo".into(),
                error_prefix: "删除本地元数据失败",
                sample_action: None,
                downstream_event: None,
            }],
            LocalDeleteConfig {
                meta_exts: HashSet::new(),
                protect_subs: false,
                direct_fastpath: false,
                enable_gc: true,
                clean_empty: false,
                dry_run: false,
            },
        )
        .await
        .unwrap();

        assert_eq!(out.strm_deleted, 1);
        assert_eq!(out.meta_deleted_or_gc, 1);
        assert!(!target_strm.exists());
        assert!(!orphan_nfo.exists());
        assert_eq!(out.errors.len(), 2);
        assert!(out.errors[0].contains("Blocked.strm"));
        assert!(out.errors[1].contains("Blocked.nfo"));
    }
}
