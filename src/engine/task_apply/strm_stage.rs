use super::super::full_sync::{PendingMetaDl, StageCloudMetaItemReq};
use super::super::overlay::ResolvedCloudChange;
use super::super::{SyncCoordinator, MAX_SAMPLE_ACTIONS};
use super::state::{
    CandidateEventSlot, CreateCandidate, PendingFolderDelete, PendingStrmDelete,
    PrevalidatedStrmCreates, TaskApplyEnv, TaskApplyPlan, TaskApplyRules,
};
use crate::metadata::{is_paired_to_stem, is_stream_tech_cache};
use crate::metadata_transfer::MetaUploadItem;
use crate::models::*;
use crate::strm::*;
use anyhow::{anyhow, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub(super) async fn refresh_wash_upgrade_strm(
    ch: &ResolvedCloudChange,
    node: &CloudNode,
    n_rel: &str,
    m_strm_root: &Path,
    dry_run: bool,
    stats: &mut SyncExecutionStats,
    plan: &mut TaskApplyPlan,
) -> Result<()> {
    let sp = match target_strm_file_path_async(m_strm_root.to_path_buf(), n_rel.to_string()).await {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(
                rel = %n_rel,
                error = %e,
                "Skipping unsafe wash-upgrade STRM path"
            );
            stats.errors.push(format!("{}: {}", n_rel, e));
            return Ok(());
        }
    };
    let sp_bg = sp.clone();
    let (refreshed, remove_errors) = tokio::task::spawn_blocking(move || {
        let mut remove_errors = Vec::new();
        if !sp_bg.exists() {
            return (false, remove_errors);
        }
        if dry_run {
            return (true, remove_errors);
        }
        if let Ok(c) = std::fs::read(&sp_bg) {
            if let Err(err) = crate::path_utils::atomic_write_file(&sp_bg, &c) {
                tracing::warn!(
                    path = %sp_bg.display(),
                    error = %err,
                    "Failed to atomically refresh wash-upgrade STRM file"
                );
            }
        }
        let (Some(pdir), Some(stem)) = (sp_bg.parent(), sp_bg.file_stem().and_then(|s| s.to_str()))
        else {
            return (true, remove_errors);
        };
        if let Ok(rd) = std::fs::read_dir(pdir) {
            for e in rd.flatten() {
                let fnm = e.file_name().to_string_lossy().to_string();
                if is_paired_to_stem(&fnm, stem) && is_stream_tech_cache(&fnm) {
                    match std::fs::remove_file(e.path()) {
                        Ok(()) => {}
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                        Err(err) => {
                            remove_errors.push(format!("清理洗版缓存文件失败 {}: {}", fnm, err));
                        }
                    }
                }
            }
        }
        (true, remove_errors)
    })
    .await
    .map_err(|e| anyhow!("洗版刷新本地 STRM 任务异常: {}", e))?;

    stats.errors.extend(remove_errors);

    if refreshed {
        stats.wash_upgrades_refreshed += 1;
        if stats.sample_actions.len() < MAX_SAMPLE_ACTIONS {
            stats.sample_actions.push(format!("[洗版刷新] {}", n_rel));
        }
        plan.downstream_events.push(DownstreamChangeEvent {
            action: "wash_upgrade".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: ch.new_path.clone().unwrap_or_default(),
            local_path: sp.to_string_lossy().to_string(),
            file_size: node.size,
        });
    }
    Ok(())
}

fn is_eligible_strm_create_candidate(cand: &CreateCandidate, rules: &TaskApplyRules) -> bool {
    if cand.node.is_dir {
        return false;
    }
    if is_excluded_by_keywords(&cand.rel_path, &rules.exclude_kws)
        || (cand.scoped_task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&cand.rel_path))
    {
        return false;
    }
    let ext = file_ext_lower(&cand.node.name);
    rules.strm_exts.contains(&ext) && !(cand.node.size > 0 && cand.node.size < rules.min_bytes)
}

pub(super) async fn prevalidate_strm_create_candidates(
    candidates: &[CreateCandidate],
    rules: &TaskApplyRules,
    pending_strm_deletes: &[PendingStrmDelete],
    pending_folder_deletes: &[PendingFolderDelete],
) -> Result<PrevalidatedStrmCreates> {
    let mut strm_batch_inputs: Vec<(PathBuf, String)> = Vec::new();
    let mut strm_slot_by_cand: Vec<Option<usize>> = Vec::with_capacity(candidates.len());

    for cand in candidates {
        if is_eligible_strm_create_candidate(cand, rules) {
            let slot = strm_batch_inputs.len();
            strm_batch_inputs.push((cand.mapping_strm_root.clone(), cand.rel_path.clone()));
            strm_slot_by_cand.push(Some(slot));
        } else {
            strm_slot_by_cand.push(None);
        }
    }

    if strm_batch_inputs.is_empty() {
        return Ok(PrevalidatedStrmCreates {
            verified_planned_creates: 0,
            strm_slot_by_cand,
            validated_strm_paths: Vec::new(),
        });
    }

    let raw_results = validate_target_strm_paths_batch_async(strm_batch_inputs).await?;
    let mut seen_paths: HashSet<PathBuf> = HashSet::new();
    let mut unique_valid_paths: Vec<PathBuf> = Vec::new();
    for path in raw_results.iter().flatten() {
        if seen_paths.insert(path.clone()) {
            unique_valid_paths.push(path.clone());
        }
    }

    let planned_strm_delete_paths: Vec<PathBuf> = pending_strm_deletes
        .iter()
        .map(|d| d.local_path.clone())
        .collect();
    let planned_folder_delete_paths: Vec<PathBuf> = pending_folder_deletes
        .iter()
        .map(|d| d.local_path.clone())
        .collect();

    let verified_planned_creates = if unique_valid_paths.is_empty() {
        0
    } else {
        tokio::task::spawn_blocking(move || {
            unique_valid_paths
                .into_iter()
                .filter(|p| {
                    !p.exists()
                        || planned_strm_delete_paths
                            .iter()
                            .any(|d| crate::path_utils::path_eq(p, d))
                        || planned_folder_delete_paths
                            .iter()
                            .any(|f| crate::path_utils::path_eq_or_starts_with(p, f))
                })
                .count()
        })
        .await
        .map_err(|e| anyhow!("校验待新建 STRM 目标状态任务异常: {}", e))?
    };

    Ok(PrevalidatedStrmCreates {
        verified_planned_creates,
        strm_slot_by_cand,
        validated_strm_paths: raw_results.into_iter().map(Some).collect(),
    })
}

pub(super) async fn stage_create_candidates(
    env: &TaskApplyEnv<'_>,
    stats: &mut SyncExecutionStats,
    plan: &TaskApplyPlan,
    strm_slot_by_cand: &[Option<usize>],
) -> Result<(
    Vec<CandidateEventSlot>,
    Vec<PendingMetaDl>,
    Vec<MetaUploadItem>,
    Vec<PendingOversizedMetaItem>,
)> {
    let mut candidate_events: Vec<CandidateEventSlot> = Vec::new();
    let mut pending_meta_dls: Vec<PendingMetaDl> = Vec::new();
    let mut pending_meta_ups: Vec<MetaUploadItem> = Vec::new();
    let mut pending_oversized_meta: Vec<PendingOversizedMetaItem> = Vec::new();
    let mut staged_meta_dsts: HashSet<PathBuf> = HashSet::new();
    let mut upload_preload_budget = crate::metadata_transfer::UploadPreloadBudget::default_caps();
    let planned_delete_files: Vec<PathBuf> = plan
        .pending_meta_deletes
        .iter()
        .map(|d| d.local_path.clone())
        .collect();
    let planned_delete_folders: Vec<PathBuf> = plan
        .pending_folder_deletes
        .iter()
        .map(|d| d.local_path.clone())
        .collect();
    let planned_delete_strms: Vec<PathBuf> = plan
        .pending_strm_deletes
        .iter()
        .map(|d| d.local_path.clone())
        .collect();

    for (cand, strm_slot) in plan.create_candidates.iter().zip(strm_slot_by_cand.iter()) {
        if let Some(slot_idx) = strm_slot {
            candidate_events.push(CandidateEventSlot::PendingStrm(*slot_idx));
            continue;
        }
        if is_excluded_by_keywords(&cand.rel_path, &env.rules.exclude_kws) {
            continue;
        }
        if cand.scoped_task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&cand.rel_path) {
            continue;
        }
        let ext = file_ext_lower(&cand.node.name);
        if env.rules.strm_exts.contains(&ext) {
            continue;
        }
        if env.rules.meta_exts.contains(&ext) {
            if let Some(dl_idx) = SyncCoordinator::stage_or_upload_cloud_meta_item(
                StageCloudMetaItemReq {
                    task: &cand.scoped_task,
                    node: &cand.node,
                    full_cp: &cand.full_cloud_path,
                    rel_path: &cand.rel_path,
                    strm_root: &cand.mapping_strm_root,
                    upload_exts: &env.rules.upload_exts,
                    planned_delete_files: &planned_delete_files,
                    planned_delete_folders: &planned_delete_folders,
                    planned_delete_strms: &planned_delete_strms,
                    dry_run: env.dry_run,
                },
                stats,
                &mut pending_meta_dls,
                &mut staged_meta_dsts,
                &mut pending_meta_ups,
                &mut pending_oversized_meta,
                &mut upload_preload_budget,
            )
            .await
            {
                candidate_events.push(CandidateEventSlot::PendingMeta(dl_idx));
            }
        }
    }

    Ok((
        candidate_events,
        pending_meta_dls,
        pending_meta_ups,
        pending_oversized_meta,
    ))
}

pub(super) async fn execute_strm_create_candidates(
    dry_run: bool,
    stats: &mut SyncExecutionStats,
    plan: &mut TaskApplyPlan,
    mut prevalidated_strms: PrevalidatedStrmCreates,
) -> Result<Vec<Option<DownstreamChangeEvent>>> {
    let candidates = std::mem::take(&mut plan.create_candidates);
    let mut strm_events: Vec<Option<DownstreamChangeEvent>> =
        vec![None; prevalidated_strms.validated_strm_paths.len()];

    for (cand, strm_slot) in candidates
        .into_iter()
        .zip(prevalidated_strms.strm_slot_by_cand)
    {
        let Some(idx) = strm_slot else {
            continue;
        };
        let strm_res = prevalidated_strms
            .validated_strm_paths
            .get_mut(idx)
            .and_then(Option::take)
            .unwrap_or_else(|| Err(anyhow!("缺少批量 STRM 路径校验结果")));
        let strm_path = match strm_res {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!(
                    rel = %cand.rel_path,
                    error = %e,
                    "Skipping unsafe STRM path in incremental sync"
                );
                stats.errors.push(format!("{}: {}", cand.rel_path, e));
                continue;
            }
        };
        let link = build_strm_content(&cand.scoped_task, &cand.full_cloud_path, &cand.rel_path);
        let outcome = match write_strm_if_changed_async(
            strm_path.clone(),
            link,
            cand.scoped_task.force_overwrite_strm,
            dry_run,
        )
        .await
        {
            Ok(outcome) => outcome,
            Err(e) => {
                stats
                    .errors
                    .push(format!("写入本地 STRM 失败 {}: {}", cand.rel_path, e));
                continue;
            }
        };
        let mut single = Vec::new();
        record_strm_write_outcome(
            outcome,
            cand.full_cloud_path,
            cand.rel_path,
            strm_path,
            cand.node.size,
            stats,
            &mut single,
        );
        if let Some(CandidateEventSlot::Ready(ev)) = single.into_iter().next() {
            if let Some(slot) = strm_events.get_mut(idx) {
                *slot = Some(ev);
            }
        }
    }

    Ok(strm_events)
}

pub(super) fn resolve_strm_candidate_slots(
    candidate_events: &mut Vec<CandidateEventSlot>,
    mut strm_events: Vec<Option<DownstreamChangeEvent>>,
) {
    let existing = std::mem::take(candidate_events);
    for slot in existing {
        match slot {
            CandidateEventSlot::PendingStrm(idx) => {
                if let Some(ev) = strm_events.get_mut(idx).and_then(Option::take) {
                    candidate_events.push(CandidateEventSlot::Ready(ev));
                }
            }
            other => candidate_events.push(other),
        }
    }
}

pub(super) fn record_strm_write_outcome(
    outcome: StrmWriteOutcome,
    full_cp: String,
    rel_path: String,
    strm_path: PathBuf,
    file_size: i64,
    stats: &mut SyncExecutionStats,
    candidate_events: &mut Vec<CandidateEventSlot>,
) {
    match outcome {
        StrmWriteOutcome::Created => {
            stats.strm_created += 1;
            if stats.sample_actions.len() < MAX_SAMPLE_ACTIONS {
                stats.sample_actions.push(format!("[+STRM] {}", rel_path));
            }
            candidate_events.push(CandidateEventSlot::Ready(DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: full_cp,
                local_path: strm_path.to_string_lossy().to_string(),
                file_size,
            }));
        }
        StrmWriteOutcome::Updated => {
            stats.strm_updated += 1;
            if stats.sample_actions.len() < MAX_SAMPLE_ACTIONS {
                stats.sample_actions.push(format!("[~STRM] {}", rel_path));
            }
            candidate_events.push(CandidateEventSlot::Ready(DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: full_cp,
                local_path: strm_path.to_string_lossy().to_string(),
                file_size,
            }));
        }
        StrmWriteOutcome::Unchanged => {}
    }
}

pub(super) fn resolve_meta_candidate_slots(
    candidate_events: &mut Vec<CandidateEventSlot>,
    mut meta_events: Vec<Option<DownstreamChangeEvent>>,
) {
    let existing = std::mem::take(candidate_events);
    for slot in existing {
        match slot {
            CandidateEventSlot::PendingMeta(idx) => {
                if let Some(ev) = meta_events.get_mut(idx).and_then(Option::take) {
                    candidate_events.push(CandidateEventSlot::Ready(ev));
                }
            }
            other => candidate_events.push(other),
        }
    }
}
