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
        if !item.local_path.exists() {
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
            out.folders_fast_deleted += 1;
        }
        out.strm_deleted += f_res.deleted_strm_count;
        out.meta_deleted_or_gc += f_res.deleted_meta_count;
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
            .any(|cf| item.local_path.starts_with(cf))
        {
            continue;
        }
        if !item.local_path.exists() {
            continue;
        }
        if !cfg.dry_run {
            match std::fs::remove_file(&item.local_path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    out.errors
                        .push(format!("删除本地 STRM 失败 {}: {}", item.rel_label, e));
                    continue;
                }
            }
        }
        out.strm_deleted += 1;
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
        if let Ok(gc_paths) = gc_after_strms_deleted_batch(
            &m_strm_root,
            &batch_paths,
            cfg.protect_subs,
            cfg.clean_empty,
            cfg.dry_run,
        ) {
            out.meta_deleted_or_gc += gc_paths.len();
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
        if !item.local_path.exists() {
            continue;
        }
        if !cfg.dry_run {
            match std::fs::remove_file(&item.local_path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    out.errors
                        .push(format!("{} {}: {}", item.error_prefix, item.rel_label, e));
                    continue;
                }
            }
        }
        out.meta_deleted_or_gc += 1;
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
