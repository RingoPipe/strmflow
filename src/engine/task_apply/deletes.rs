use super::super::overlay::ResolvedCloudChange;
use super::super::{SyncCoordinator, MAX_SAMPLE_ACTIONS};
use super::state::{
    LocalDeleteConfig, LocalDeleteOutcome, PendingFolderDelete, PendingMetaDelete,
    PendingStrmDelete, TaskApplyPlan, TaskClassifyCtx,
};
use crate::metadata::{
    count_surviving_main_strms, gc_after_strms_deleted_batch, smart_delete_local_folder_subtree,
};
use crate::models::{DownstreamChangeEvent, SyncExecutionStats};
use crate::strm::{file_ext_lower, target_strm_file_path_async};
use anyhow::{anyhow, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(super) async fn handle_moved_file_old_location(
    ch: &ResolvedCloudChange,
    o_rel: String,
    cloud_fp: String,
    ctx: &TaskClassifyCtx<'_>,
    stats: &mut SyncExecutionStats,
    plan: &mut TaskApplyPlan,
) -> Result<()> {
    let old_ext = file_ext_lower(&ch.old_name);
    if ctx.rules.strm_exts.contains(&old_ext) {
        match target_strm_file_path_async(ctx.m_strm_root.to_path_buf(), o_rel.clone()).await {
            Ok(sp) => {
                if path_exists_or_inaccessible(&sp).await {
                    plan.pending_strm_deletes.push(PendingStrmDelete {
                        local_path: sp,
                        rel_label: o_rel,
                        mapping_strm_root: ctx.m_strm_root.to_path_buf(),
                        cloud_full_path: cloud_fp,
                    });
                }
            }
            Err(e) => {
                tracing::warn!(
                    rel = %o_rel,
                    error = %e,
                    "Skipping unsafe old STRM delete path on move/rename"
                );
                stats.errors.push(format!("{}: {}", o_rel, e));
            }
        }
    } else if ctx.rules.meta_exts.contains(&old_ext) {
        let old_meta =
            match SyncCoordinator::join_rel_async(ctx.m_strm_root.to_path_buf(), o_rel.clone())
                .await
            {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(
                        rel = %o_rel,
                        error = %e,
                        "Skipping unsafe old metadata delete path on move/rename"
                    );
                    stats.errors.push(format!("{}: {}", o_rel, e));
                    return Ok(());
                }
            };
        if tokio::fs::try_exists(&old_meta).await.unwrap_or(false) {
            plan.pending_meta_deletes.push(PendingMetaDelete {
                local_path: old_meta,
                rel_label: o_rel,
                error_prefix: "清理迁移旧元数据失败",
                sample_action: None,
                downstream_event: None,
            });
        }
    }
    Ok(())
}

pub(super) async fn enqueue_folder_delete_if_exists(
    m_strm_root: &Path,
    o_rel: String,
    cloud_fp: String,
    warn_msg: &str,
    err_prefix: &str,
    stats: &mut SyncExecutionStats,
    plan: &mut TaskApplyPlan,
) -> Result<()> {
    let root_bg = m_strm_root.to_path_buf();
    let rel_bg = o_rel.clone();
    let folder_probe = tokio::task::spawn_blocking(move || {
        let local_folder = SyncCoordinator::join_rel(&root_bg, &rel_bg)?;
        let est_opt = if local_folder.exists() {
            Some(count_surviving_main_strms(&local_folder))
        } else {
            None
        };
        Ok::<_, anyhow::Error>((local_folder, est_opt))
    })
    .await
    .map_err(|e| anyhow!("{}: {}", err_prefix, e))?;

    match folder_probe {
        Ok((local_folder, Some(est_strms))) => {
            plan.pending_folder_deletes.push(PendingFolderDelete {
                local_path: local_folder,
                rel_label: o_rel,
                est_strm_count: est_strms,
                mapping_strm_root: m_strm_root.to_path_buf(),
                cloud_full_path: cloud_fp,
            });
        }
        Ok((_, None)) => {}
        Err(e) => {
            tracing::warn!(rel = %o_rel, error = %e, "{}", warn_msg);
            stats.errors.push(format!("{}: {}", o_rel, e));
        }
    }
    Ok(())
}

/// Pure existence check for pre-breaker pruning: only returns `false` when `symlink_metadata`
/// confirms `NotFound`. Permission/ACL/directory errors still return `true` so they cannot
/// shrink `planned_strm_deletes` and bypass the delete circuit breaker.
pub(super) async fn path_exists_or_inaccessible(path: &Path) -> bool {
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

pub(super) async fn probe_pending_file_deletes(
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

pub(super) async fn run_blocking_local_deletes(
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
