use super::super::types::{CloudMetaCandidate, CloudMetaCandidateKind};
use crate::engine::SyncCoordinator;
use crate::filemanager::path_to_display_slash;
use crate::metadata::{compute_file_md5, is_stream_tech_cache};
use crate::models::{default_meta_exts, CloudNode, SyncTask};
use crate::path_confinement::resolve_allowed_target_path_with_roots_for_data_dir;
use crate::strm::{
    is_bdmv_or_dvd_fragment, is_excluded_by_keywords, parse_ext_set, parse_keywords,
    ScopedRootValidator,
};
use anyhow::Result;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const MAX_SAMPLE_NAMES: usize = 6;

pub(super) struct LocalClassifyInput {
    pub(super) coord: SyncCoordinator,
    pub(super) allowed_roots: Vec<PathBuf>,
    pub(super) local_dir_raw: PathBuf,
    pub(super) cloud_dir_path: String,
    pub(super) scope_rel: String,
    pub(super) task: SyncTask,
    pub(super) subtree_files: Vec<(CloudNode, String)>,
}

pub(super) struct LocalClassifyOutput {
    pub(super) local_dir: PathBuf,
    pub(super) candidates: Vec<CloudMetaCandidate>,
    pub(super) missing_local_count: usize,
    pub(super) diff_local_count: usize,
    pub(super) synced_identical_count: usize,
    pub(super) oversized_count: usize,
    pub(super) sample_missing_names: Vec<String>,
    pub(super) sample_diff_names: Vec<String>,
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

pub(super) fn classify_candidates_blocking(
    input: LocalClassifyInput,
) -> Result<LocalClassifyOutput> {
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
