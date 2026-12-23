use super::super::emby_path::{ManualEmbyTaskBinding, ResolvedManualEmbyPath};
use super::types::{
    CloudMetaCandidate, CloudMetaCandidateKind, CloudMetaPlan, EmbyForceRefreshInspectResp,
    MatchedTaskSummary,
};
use crate::engine::SyncCoordinator;
use crate::filemanager::{
    collect_allowed_local_roots, path_to_display_slash, run_blocking_fs, BlockingFsTier,
};
use crate::metadata::{compute_file_md5, is_stream_tech_cache};
use crate::models::{default_meta_exts, CloudNode, DriveRecord, SyncTask};
use crate::path_confinement::{join_rel_path, resolve_allowed_target_path_with_roots_for_data_dir};
use crate::strm::{
    is_bdmv_or_dvd_fragment, is_excluded_by_keywords, parse_ext_set, parse_keywords,
    ScopedRootValidator,
};
use anyhow::Result;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const MAX_SAMPLE_NAMES: usize = 6;

fn empty_plan(
    resolved: &ResolvedManualEmbyPath,
    matched_task: Option<MatchedTaskSummary>,
    reason: Option<String>,
) -> CloudMetaPlan {
    CloudMetaPlan {
        inspect: EmbyForceRefreshInspectResp {
            resolved_path: resolved.effective_path.clone(),
            rewritten_from: resolved.rewritten_from,
            matched_task,
            cloud_meta_count: 0,
            missing_local_count: 0,
            diff_local_count: 0,
            synced_identical_count: 0,
            oversized_count: 0,
            sample_missing_names: Vec::new(),
            sample_diff_names: Vec::new(),
            can_pull_cloud_meta: false,
            reason,
        },
        task: None,
        drive: None,
        local_dir: None,
        mount_root: String::new(),
        allowed_roots: Vec::new(),
        candidates: Vec::new(),
    }
}

fn parent_rel_path(rel: &str) -> Option<String> {
    let clean = rel.trim_matches(['/', '\\']);
    if clean.is_empty() {
        return None;
    }
    match clean.rsplit_once('/') {
        Some((parent, _)) => Some(parent.to_string()),
        None => Some(String::new()),
    }
}

async fn resolve_cloud_folder_scope(
    coord: &SyncCoordinator,
    binding: &ManualEmbyTaskBinding,
) -> Result<Option<(String, String, String)>> {
    let direct_cloud = binding.cloud_path_for_rel(&binding.rel_path);
    if let Some(fid) = coord
        .db
        .find_folder_id_by_path(&binding.drive_id, &direct_cloud)
        .await?
    {
        return Ok(Some((fid, binding.rel_path.clone(), direct_cloud)));
    }
    if let Some(parent_rel) = parent_rel_path(&binding.rel_path) {
        let parent_cloud = binding.cloud_path_for_rel(&parent_rel);
        if let Some(fid) = coord
            .db
            .find_folder_id_by_path(&binding.drive_id, &parent_cloud)
            .await?
        {
            return Ok(Some((fid, parent_rel, parent_cloud)));
        }
    }
    Ok(None)
}

fn classify_local_meta_status(dst: &Path, node: &CloudNode) -> CloudMetaCandidateKind {
    let Ok(md) = std::fs::metadata(dst) else {
        return CloudMetaCandidateKind::MissingLocal;
    };
    if !md.is_file() {
        return CloudMetaCandidateKind::DiffLocal;
    }
    let same_content = if !node.md5_checksum.is_empty() {
        if node.size >= 0 && md.len() != node.size as u64 {
            false
        } else {
            compute_file_md5(dst)
                .map(|m| m.eq_ignore_ascii_case(&node.md5_checksum))
                .unwrap_or(false)
        }
    } else {
        node.size >= 0 && md.len() == node.size as u64
    };
    if same_content {
        CloudMetaCandidateKind::SyncedIdentical
    } else {
        CloudMetaCandidateKind::DiffLocal
    }
}

fn resolve_task_meta_exts(task: &SyncTask) -> HashSet<String> {
    let configured = parse_ext_set(&task.meta_exts);
    if configured.is_empty() {
        parse_ext_set(&default_meta_exts())
    } else {
        configured
    }
}

struct LocalClassifyInput {
    coord: SyncCoordinator,
    allowed_roots: Vec<PathBuf>,
    local_dir_raw: PathBuf,
    cloud_dir_path: String,
    scope_rel: String,
    task: SyncTask,
    subtree_files: Vec<(CloudNode, String)>,
}

struct LocalClassifyOutput {
    local_dir: PathBuf,
    candidates: Vec<CloudMetaCandidate>,
    missing_local_count: usize,
    diff_local_count: usize,
    synced_identical_count: usize,
    oversized_count: usize,
    sample_missing_names: Vec<String>,
    sample_diff_names: Vec<String>,
}

fn classify_candidates_blocking(input: LocalClassifyInput) -> Result<LocalClassifyOutput> {
    let data_dir = input.coord.db.data_dir().map(Path::to_path_buf);
    let local_dir = resolve_allowed_target_path_with_roots_for_data_dir(
        data_dir.as_deref(),
        &input.local_dir_raw.to_string_lossy(),
        &input.allowed_roots,
    )?;
    let mut validator =
        ScopedRootValidator::with_guards(&local_dir, Some(input.allowed_roots.clone()), data_dir)?;
    let meta_exts = resolve_task_meta_exts(&input.task);
    let exclude_kw = parse_keywords(&input.task.exclude_keywords);
    let max_meta_bytes = (input.task.max_meta_size_mb as i64).saturating_mul(1024 * 1024);
    let cloud_base = input.cloud_dir_path.trim_end_matches('/');

    let mut candidates = Vec::new();
    let mut missing_local_count = 0usize;
    let mut diff_local_count = 0usize;
    let mut synced_identical_count = 0usize;
    let mut oversized_count = 0usize;
    let mut sample_missing_names = Vec::new();
    let mut sample_diff_names = Vec::new();

    for (node, rel_under_dir) in input.subtree_files {
        if node.is_dir || is_stream_tech_cache(&node.name) {
            continue;
        }
        let ext = Path::new(&node.name)
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
            .unwrap_or_default();
        if !meta_exts.contains(&ext) {
            continue;
        }
        let task_rel = if input.scope_rel.is_empty() {
            rel_under_dir.clone()
        } else {
            format!("{}/{}", input.scope_rel.trim_matches('/'), rel_under_dir)
        };
        if is_excluded_by_keywords(&task_rel, &exclude_kw)
            || (input.task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&task_rel))
        {
            continue;
        }
        if max_meta_bytes > 0 && node.size > max_meta_bytes {
            oversized_count += 1;
            continue;
        }
        let Ok(dst) = validator.safe_join(&rel_under_dir) else {
            continue;
        };
        let kind = classify_local_meta_status(&dst, &node);
        match kind {
            CloudMetaCandidateKind::MissingLocal => {
                missing_local_count += 1;
                if sample_missing_names.len() < MAX_SAMPLE_NAMES {
                    sample_missing_names.push(rel_under_dir.clone());
                }
            }
            CloudMetaCandidateKind::DiffLocal => {
                diff_local_count += 1;
                if sample_diff_names.len() < MAX_SAMPLE_NAMES {
                    sample_diff_names.push(rel_under_dir.clone());
                }
            }
            CloudMetaCandidateKind::SyncedIdentical => {
                synced_identical_count += 1;
            }
        }
        let full_cp = format!("{}/{}", cloud_base, rel_under_dir.trim_start_matches('/'));
        let dst_display = path_to_display_slash(&dst);
        candidates.push(CloudMetaCandidate {
            node,
            full_cp,
            rel_path: task_rel,
            dst,
            dst_display,
            kind,
        });
    }

    Ok(LocalClassifyOutput {
        local_dir,
        candidates,
        missing_local_count,
        diff_local_count,
        synced_identical_count,
        oversized_count,
        sample_missing_names,
        sample_diff_names,
    })
}

pub(super) async fn inspect_manual_emby_metadata_plan(
    coord: &SyncCoordinator,
    resolved: &ResolvedManualEmbyPath,
    tasks: &[SyncTask],
    drives: &[DriveRecord],
) -> Result<CloudMetaPlan> {
    let Some(binding) = resolved.binding.as_ref() else {
        return Ok(empty_plan(
            resolved,
            None,
            Some("未匹配到关联的网盘同步任务（仅可执行 Emby 刷新）".into()),
        ));
    };
    let Some(task) = tasks.iter().find(|t| t.id == binding.task_id).cloned() else {
        return Ok(empty_plan(
            resolved,
            None,
            Some("关联的同步任务不存在或已删除".into()),
        ));
    };
    let Some(drive) = drives
        .iter()
        .find(|d| d.drive_id == binding.drive_id)
        .cloned()
    else {
        return Ok(empty_plan(
            resolved,
            None,
            Some("关联的网盘记录不存在".into()),
        ));
    };

    let Some((folder_id, scope_rel, cloud_dir_path)) =
        resolve_cloud_folder_scope(coord, binding).await?
    else {
        let fallback_local = if binding.rel_path.is_empty() {
            binding.strm_root.clone()
        } else {
            join_rel_path(&binding.strm_root, &binding.rel_path)
                .unwrap_or_else(|_| binding.strm_root.clone())
        };
        let summary = MatchedTaskSummary {
            task_id: task.id,
            task_name: task.name,
            drive_id: drive.drive_id,
            drive_name: drive.drive_name,
            cloud_dir_path: binding.cloud_path_for_rel(&binding.rel_path),
            local_dir_path: path_to_display_slash(&fallback_local),
            conflict_policy: format!("{:?}", task.conflict_policy),
            download_missing_meta: task.download_missing_meta,
        };
        return Ok(empty_plan(
            resolved,
            Some(summary),
            Some("网盘索引中未找到对应目录（请先执行该网盘目录同步）".into()),
        ));
    };

    let local_dir_raw = if scope_rel.is_empty() {
        binding.strm_root.clone()
    } else {
        join_rel_path(&binding.strm_root, &scope_rel)?
    };
    let subtree_files = coord
        .db
        .list_subtree_files_with_rel_path(&drive.drive_id, &folder_id)
        .await?;
    let allowed_roots = collect_allowed_local_roots(coord).await?;

    let classify_in = LocalClassifyInput {
        coord: coord.clone(),
        allowed_roots: allowed_roots.clone(),
        local_dir_raw,
        cloud_dir_path: cloud_dir_path.clone(),
        scope_rel,
        task: task.clone(),
        subtree_files,
    };
    let classified = run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "Emby 刷新元数据探测",
        move || classify_candidates_blocking(classify_in),
    )
    .await?;

    let cloud_meta_count = classified.candidates.len() + classified.oversized_count;
    let can_pull_cloud_meta = classified.missing_local_count > 0 || classified.diff_local_count > 0;
    let reason = if cloud_meta_count == 0 {
        Some("网盘当前目录未检测到匹配的元数据或图片文件".into())
    } else if !can_pull_cloud_meta && classified.oversized_count > 0 {
        Some(format!(
            "网盘元数据均超出体积上限（{} 个超限已跳过）",
            classified.oversized_count
        ))
    } else if !can_pull_cloud_meta {
        Some("本地元数据已与网盘完全一致，无需重复拉取".into())
    } else {
        None
    };

    let matched_task = MatchedTaskSummary {
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        drive_id: drive.drive_id.clone(),
        drive_name: drive.drive_name.clone(),
        cloud_dir_path,
        local_dir_path: path_to_display_slash(&classified.local_dir),
        conflict_policy: format!("{:?}", task.conflict_policy),
        download_missing_meta: task.download_missing_meta,
    };

    Ok(CloudMetaPlan {
        inspect: EmbyForceRefreshInspectResp {
            resolved_path: resolved.effective_path.clone(),
            rewritten_from: resolved.rewritten_from,
            matched_task: Some(matched_task),
            cloud_meta_count,
            missing_local_count: classified.missing_local_count,
            diff_local_count: classified.diff_local_count,
            synced_identical_count: classified.synced_identical_count,
            oversized_count: classified.oversized_count,
            sample_missing_names: classified.sample_missing_names,
            sample_diff_names: classified.sample_diff_names,
            can_pull_cloud_meta,
            reason,
        },
        task: Some(task),
        drive: Some(drive),
        local_dir: Some(classified.local_dir),
        mount_root: binding.mount_root.clone(),
        allowed_roots,
        candidates: classified.candidates,
    })
}

pub(in crate::api::integrations) async fn inspect_manual_emby_metadata(
    coord: &SyncCoordinator,
    resolved: &ResolvedManualEmbyPath,
    tasks: &[SyncTask],
    drives: &[DriveRecord],
) -> Result<EmbyForceRefreshInspectResp> {
    let plan = inspect_manual_emby_metadata_plan(coord, resolved, tasks, drives).await?;
    Ok(plan.inspect)
}
