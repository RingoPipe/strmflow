use super::approval_snapshot::ApprovalLiveSnapshot;
use crate::engine::{SyncCoordinator, MAX_SAMPLE_ACTIONS};
use crate::metadata::{gc_after_strms_deleted_batch, smart_delete_local_folder_subtree};
use crate::models::{DownstreamChangeEvent, SyncTask};
use anyhow::{anyhow, bail, Result};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub(super) struct ApprovalMappingRoot {
    raw_root: PathBuf,
    canonical_root: Option<PathBuf>,
    cloud_path: String,
}

pub(super) fn build_approval_mapping_roots(task: Option<&SyncTask>) -> Vec<ApprovalMappingRoot> {
    let Some(task) = task else {
        return Vec::new();
    };
    let base_strm_root = PathBuf::from(&task.strm_output_dir);
    task.effective_mappings()
        .into_iter()
        .filter_map(|mapping| {
            let raw_root =
                SyncCoordinator::resolve_mapping_strm_root(&base_strm_root, &mapping.strm_sub_dir);
            if raw_root.as_os_str().is_empty() {
                return None;
            }
            let canonical_root = crate::path_utils::canonicalize_clean(&raw_root).ok();
            let cloud_path = crate::path_utils::norm_slash_path(&mapping.cloud_path);
            Some(ApprovalMappingRoot {
                raw_root,
                canonical_root,
                cloud_path,
            })
        })
        .collect()
}

fn resolve_approval_cloud_rel_path(
    local_path: &Path,
    canonical_path: &Path,
    mapping_roots: &[ApprovalMappingRoot],
) -> String {
    let matched = mapping_roots
        .iter()
        .filter(|m| crate::path_utils::path_eq_or_starts_with(local_path, &m.raw_root))
        .max_by_key(|m| m.raw_root.as_os_str().len())
        .map(|m| (m, local_path.strip_prefix(&m.raw_root).ok()))
        .or_else(|| {
            mapping_roots
                .iter()
                .filter_map(|m| {
                    let canon = m.canonical_root.as_deref()?;
                    crate::path_utils::path_eq_or_starts_with(canonical_path, canon)
                        .then_some((m, canon))
                })
                .max_by_key(|(_, canon)| canon.as_os_str().len())
                .map(|(m, canon)| (m, canonical_path.strip_prefix(canon).ok()))
        });
    let Some((mapping, Some(rel_os))) = matched else {
        return String::new();
    };
    if mapping.cloud_path.is_empty() {
        return String::new();
    }
    let rel_raw = rel_os.to_string_lossy().replace('\\', "/");
    let rel = rel_raw.trim_matches('/');
    if rel.is_empty() {
        mapping.cloud_path.clone()
    } else if mapping.cloud_path == "/" {
        format!("/{}", rel)
    } else {
        format!("{}/{}", mapping.cloud_path, rel)
    }
}

pub(super) struct ApprovalDeleteContext {
    pub(super) batch_id: String,
    pub(super) effective_roots: Vec<PathBuf>,
    pub(super) mapping_roots: Vec<ApprovalMappingRoot>,
    pub(super) delete_folder_paths: Vec<String>,
    pub(super) delete_strm_paths: Vec<String>,
    pub(super) delete_meta_paths: Vec<String>,
    pub(super) meta_exts: HashSet<String>,
    pub(super) protect_subs: bool,
    pub(super) enable_orphan_gc: bool,
    pub(super) clean_empty_folders: bool,
    pub(super) direct_folder_delete_fastpath: bool,
    pub(super) live_snapshot: Option<ApprovalLiveSnapshot>,
}

#[derive(Default)]
pub(super) struct ApprovalDeleteOutcome {
    pub(super) strm_deleted: usize,
    pub(super) meta_deleted_or_gc: usize,
    pub(super) folders_fast_deleted: usize,
    pub(super) sample_actions: Vec<String>,
    pub(super) downstream_events: Vec<DownstreamChangeEvent>,
}

fn inspect_approval_target(
    batch_id: &str,
    path: &Path,
    kind_label: &str,
) -> Result<Option<(std::fs::Metadata, PathBuf)>> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => bail!(
            "读取挂起批准批次 '{}' 的{}元数据失败 ({}): {}",
            batch_id,
            kind_label,
            path.display(),
            e
        ),
    };
    if meta.file_type().is_symlink() {
        return Ok(None);
    }
    let canonical = match crate::path_utils::canonicalize_clean(path) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => bail!(
            "解析挂起批准批次 '{}' 的{}规范路径失败 ({}): {}",
            batch_id,
            kind_label,
            path.display(),
            e
        ),
    };
    Ok(Some((meta, canonical)))
}

fn resolve_matching_root<'a>(
    path: &Path,
    effective_roots: &'a [PathBuf],
    canonical_roots: &'a [PathBuf],
) -> Option<&'a Path> {
    effective_roots
        .iter()
        .filter(|r| !r.as_os_str().is_empty() && crate::path_utils::path_eq_or_starts_with(path, r))
        .max_by_key(|r| r.as_os_str().len())
        .map(PathBuf::as_path)
        .or_else(|| {
            canonical_roots
                .iter()
                .filter(|r| crate::path_utils::path_eq_or_starts_with(path, r))
                .max_by_key(|r| r.as_os_str().len())
                .map(PathBuf::as_path)
        })
}

fn format_approval_rel_label(
    path: &Path,
    effective_roots: &[PathBuf],
    canonical_roots: &[PathBuf],
) -> String {
    let rel = resolve_matching_root(path, effective_roots, canonical_roots)
        .and_then(|root| path.strip_prefix(root).ok())
        .unwrap_or(path);
    rel.to_string_lossy().replace('\\', "/")
}

fn execute_approval_folder_deletes(
    ctx: &ApprovalDeleteContext,
    canonical_roots: &[PathBuf],
    outcome: &mut ApprovalDeleteOutcome,
) -> Result<()> {
    for fp in &ctx.delete_folder_paths {
        let p = PathBuf::from(fp);
        let Some((meta, canonical_p)) = inspect_approval_target(&ctx.batch_id, &p, "目录")?
        else {
            continue;
        };
        let Some(canon_root) = canonical_roots
            .iter()
            .filter(|r| crate::path_utils::path_strictly_within(&canonical_p, r))
            .max_by_key(|r| r.as_os_str().len())
        else {
            continue;
        };
        if !meta.is_dir() {
            bail!(
                "挂起批准批次 '{}' 的待删目录路径不是目录 ({})",
                ctx.batch_id,
                canonical_p.display()
            );
        }
        if ctx
            .live_snapshot
            .as_ref()
            .is_some_and(|snap| snap.folder_has_expected_media(&p, &canonical_p))
        {
            if outcome.sample_actions.len() < MAX_SAMPLE_ACTIONS {
                outcome.sample_actions.push(format!(
                    "[跳过已恢复目录] {}",
                    format_approval_rel_label(&canonical_p, &ctx.effective_roots, canonical_roots)
                ));
            }
            continue;
        }
        let r = smart_delete_local_folder_subtree(
            canon_root,
            &canonical_p,
            &ctx.meta_exts,
            ctx.protect_subs,
            ctx.direct_folder_delete_fastpath,
            false,
        )?;
        outcome.strm_deleted += r.deleted_strm_count;
        outcome.meta_deleted_or_gc += r.deleted_meta_count;
        if r.used_direct_fastpath {
            outcome.folders_fast_deleted += 1;
        }
        outcome.downstream_events.push(DownstreamChangeEvent {
            action: "delete".into(),
            media_kind: "folder".into(),
            is_dir: true,
            cloud_rel_path: resolve_approval_cloud_rel_path(&p, &canonical_p, &ctx.mapping_roots),
            local_path: p.to_string_lossy().to_string(),
            file_size: 0,
        });
        if (r.deleted_strm_count > 0 || r.deleted_meta_count > 0 || r.used_direct_fastpath)
            && outcome.sample_actions.len() < MAX_SAMPLE_ACTIONS
        {
            outcome.sample_actions.push(format!(
                "[-目录] {} (-{} STRM{})",
                format_approval_rel_label(&canonical_p, &ctx.effective_roots, canonical_roots),
                r.deleted_strm_count,
                if r.deleted_meta_count > 0 {
                    format!(", -{} 元数据", r.deleted_meta_count)
                } else {
                    String::new()
                }
            ));
        }
    }
    Ok(())
}

fn execute_approval_strm_deletes(
    ctx: &ApprovalDeleteContext,
    canonical_roots: &[PathBuf],
    outcome: &mut ApprovalDeleteOutcome,
) -> Result<()> {
    let mut deleted_by_root: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    for sp_s in &ctx.delete_strm_paths {
        let sp = PathBuf::from(sp_s);
        let Some((_meta, canonical_sp)) = inspect_approval_target(&ctx.batch_id, &sp, "STRM")?
        else {
            continue;
        };
        let Some(canon_root) = canonical_roots
            .iter()
            .filter(|r| crate::path_utils::path_strictly_within(&canonical_sp, r))
            .max_by_key(|r| r.as_os_str().len())
        else {
            continue;
        };
        if ctx
            .live_snapshot
            .as_ref()
            .is_some_and(|snap| snap.is_strm_expected(&sp, &canonical_sp))
        {
            if outcome.sample_actions.len() < MAX_SAMPLE_ACTIONS {
                outcome.sample_actions.push(format!(
                    "[跳过已恢复 STRM] {}",
                    format_approval_rel_label(&canonical_sp, &ctx.effective_roots, canonical_roots)
                ));
            }
            continue;
        }
        // Confined non-symlink non-file entries (e.g. a blocking directory) intentionally
        // fail in `remove_file` so the batch errors out and retains the pending approval row.
        std::fs::remove_file(&canonical_sp).map_err(|e| {
            anyhow!(
                "删除挂起批准批次 '{}' 的 STRM 文件失败 ({}): {}",
                ctx.batch_id,
                canonical_sp.display(),
                e
            )
        })?;
        outcome.strm_deleted += 1;
        outcome.downstream_events.push(DownstreamChangeEvent {
            action: "delete".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: resolve_approval_cloud_rel_path(&sp, &canonical_sp, &ctx.mapping_roots),
            local_path: sp.to_string_lossy().to_string(),
            file_size: 0,
        });
        if outcome.sample_actions.len() < MAX_SAMPLE_ACTIONS {
            outcome.sample_actions.push(format!(
                "[-STRM] {}",
                format_approval_rel_label(&canonical_sp, &ctx.effective_roots, canonical_roots)
            ));
        }
        deleted_by_root
            .entry(canon_root.to_path_buf())
            .or_default()
            .push(canonical_sp);
    }
    if ctx.enable_orphan_gc {
        for (root, deleted_strms) in &deleted_by_root {
            if let Ok(gc) = gc_after_strms_deleted_batch(
                root,
                deleted_strms,
                ctx.protect_subs,
                ctx.clean_empty_folders,
                false,
            ) {
                outcome.meta_deleted_or_gc += gc.len();
                for g in &gc {
                    if outcome.sample_actions.len() >= MAX_SAMPLE_ACTIONS {
                        break;
                    }
                    outcome.sample_actions.push(format!(
                        "[-元数据] {}",
                        format_approval_rel_label(g, &ctx.effective_roots, canonical_roots)
                    ));
                }
            }
        }
    }
    Ok(())
}

fn execute_approval_meta_deletes(
    ctx: &ApprovalDeleteContext,
    canonical_roots: &[PathBuf],
    outcome: &mut ApprovalDeleteOutcome,
) -> Result<()> {
    for mp_s in &ctx.delete_meta_paths {
        let mp = PathBuf::from(mp_s);
        let Some((_meta, canonical_mp)) = inspect_approval_target(&ctx.batch_id, &mp, "元数据")?
        else {
            continue;
        };
        if !canonical_roots
            .iter()
            .any(|root| crate::path_utils::path_strictly_within(&canonical_mp, root))
        {
            continue;
        }
        if ctx
            .live_snapshot
            .as_ref()
            .is_some_and(|snap| snap.is_meta_expected(&mp, &canonical_mp))
        {
            if outcome.sample_actions.len() < MAX_SAMPLE_ACTIONS {
                outcome.sample_actions.push(format!(
                    "[跳过已恢复元数据] {}",
                    format_approval_rel_label(&canonical_mp, &ctx.effective_roots, canonical_roots)
                ));
            }
            continue;
        }
        // Confined non-symlink non-file entries intentionally fail in `remove_file`
        // so obstructed deletes return Err and retain the pending approval row.
        std::fs::remove_file(&canonical_mp).map_err(|e| {
            anyhow!(
                "删除挂起批准批次 '{}' 的元数据文件失败 ({}): {}",
                ctx.batch_id,
                canonical_mp.display(),
                e
            )
        })?;
        outcome.meta_deleted_or_gc += 1;
        if outcome.sample_actions.len() < MAX_SAMPLE_ACTIONS {
            outcome.sample_actions.push(format!(
                "[-元数据] {}",
                format_approval_rel_label(&canonical_mp, &ctx.effective_roots, canonical_roots)
            ));
        }
    }
    Ok(())
}

pub(super) fn execute_approval_deletions_blocking(
    ctx: ApprovalDeleteContext,
) -> Result<ApprovalDeleteOutcome> {
    let canonical_roots: Vec<PathBuf> = ctx
        .effective_roots
        .iter()
        .filter(|r| !r.as_os_str().is_empty())
        .filter_map(|r| crate::path_utils::canonicalize_clean(r).ok())
        .filter(|r| r.is_dir())
        .collect();
    let mut outcome = ApprovalDeleteOutcome::default();
    execute_approval_folder_deletes(&ctx, &canonical_roots, &mut outcome)?;
    execute_approval_strm_deletes(&ctx, &canonical_roots, &mut outcome)?;
    execute_approval_meta_deletes(&ctx, &canonical_roots, &mut outcome)?;
    Ok(outcome)
}
