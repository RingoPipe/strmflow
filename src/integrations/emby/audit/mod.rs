mod local_scan;
mod probe_302;
mod server_items;

#[cfg(test)]
mod tests;

use crate::engine::SyncCoordinator;
use crate::filemanager::collect_allowed_local_roots;
use crate::integrations::mapping::apply_prefix_rules;
use crate::integrations::IntegrationDispatcher;
use crate::models::{AppConfig, EmbyServerConfig, MediaServerType, SyncTask};
use crate::path_confinement::{
    path_to_display_slash, resolve_allowed_target_path_with_roots_for_data_dir,
};
use crate::path_utils::{norm_slash_path, PathLookupSet};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const AUDIT_DEFAULT_SAMPLE_LIMIT: usize = 50;
pub const AUDIT_MAX_SAMPLE_LIMIT: usize = 200;
pub const AUDIT_DEFAULT_TIMEOUT_MS: u64 = 5_000;
pub const AUDIT_MAX_TIMEOUT_MS: u64 = 5_000;
pub const AUDIT_MIN_TIMEOUT_MS: u64 = 100;
pub const AUDIT_MAX_CONCURRENCY: usize = 4;
pub const AUDIT_CONSECUTIVE_429_ABORT: usize = 2;
const MAX_REPORT_ITEMS: usize = 500;

fn default_true() -> bool {
    true
}

fn default_sample_limit() -> usize {
    AUDIT_DEFAULT_SAMPLE_LIMIT
}

fn default_timeout_ms() -> u64 {
    AUDIT_DEFAULT_TIMEOUT_MS
}

#[derive(Debug, Clone, Deserialize)]
pub struct EmbyAuditRequest {
    #[serde(default)]
    pub library_id: Option<String>,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default = "default_true")]
    pub check_302: bool,
    #[serde(default = "default_sample_limit")]
    pub sample_limit: usize,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditGhostItem {
    pub item_id: String,
    pub name: String,
    pub server_path: String,
    pub mapped_local_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditUnindexedStrm {
    pub local_path: String,
    pub mapped_server_path: String,
    pub target_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditInvalidStrm {
    pub local_path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditProbeCategory {
    Ok2xx3xx,
    Broken4xx5xx,
    TimeoutOrNetworkError,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditProbeSample {
    pub local_path: String,
    pub target_url: String,
    pub status: Option<u16>,
    pub category: AuditProbeCategory,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AuditProbeSummary {
    pub enabled: bool,
    pub sample_limit: usize,
    pub timeout_ms: u64,
    pub sampled_count: usize,
    pub ok_2xx_3xx: usize,
    pub broken_4xx_5xx: usize,
    pub timeout_or_network_error: usize,
    pub aborted_due_to_429: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyAuditReport {
    pub server_id: String,
    pub server_name: String,
    pub server_type: MediaServerType,
    pub scanned_roots: Vec<String>,
    pub server_item_count: usize,
    pub local_strm_count: usize,
    pub ghost_server_items: Vec<AuditGhostItem>,
    pub unindexed_local_strms: Vec<AuditUnindexedStrm>,
    pub invalid_strm_files: Vec<AuditInvalidStrm>,
    pub probe_summary: AuditProbeSummary,
    pub dead_302_samples: Vec<AuditProbeSample>,
}

fn collect_audit_candidate_roots(
    cfg: &AppConfig,
    tasks: &[SyncTask],
    task_id: Option<&str>,
) -> Result<Vec<PathBuf>> {
    let mut raw_roots = Vec::new();
    if let Some(tid) = task_id.map(str::trim).filter(|s| !s.is_empty()) {
        let Some(task) = tasks.iter().find(|t| t.id == tid) else {
            bail!("未找到指定同步任务: {}", tid);
        };
        raw_roots.extend(SyncCoordinator::collect_task_strm_roots(task));
    } else {
        for task in tasks {
            raw_roots.extend(SyncCoordinator::collect_task_strm_roots(task));
        }
        let default_root = cfg.strm_defaults.default_strm_output_root.trim();
        if !default_root.is_empty() {
            raw_roots.push(PathBuf::from(default_root));
        }
    }
    Ok(raw_roots)
}

fn resolve_confined_audit_roots(
    raw_roots: &[PathBuf],
    data_dir: Option<&Path>,
    allowed_roots: &[PathBuf],
) -> Vec<PathBuf> {
    let mut resolved: Vec<PathBuf> = Vec::new();
    for raw in raw_roots {
        let raw_str = raw.to_string_lossy();
        if raw_str.trim().is_empty() {
            continue;
        }
        if let Ok(canon) =
            resolve_allowed_target_path_with_roots_for_data_dir(data_dir, &raw_str, allowed_roots)
        {
            if canon.is_dir()
                && !resolved
                    .iter()
                    .any(|r| crate::path_utils::path_eq(r, &canon))
            {
                resolved.push(canon);
            }
        }
    }
    resolved
}

fn path_within_any_root(path_str: &str, roots: &[PathBuf]) -> bool {
    if roots.is_empty() {
        return true;
    }
    let normalized = norm_slash_path(path_str);
    roots.iter().any(|root| {
        let root_norm = norm_slash_path(&path_to_display_slash(root));
        crate::path_utils::is_strict_descendant_path(&normalized, &root_norm)
            || normalized.eq_ignore_ascii_case(&root_norm)
    })
}

pub async fn audit_emby_library(
    coord: &SyncCoordinator,
    dispatcher: &IntegrationDispatcher,
    cfg: &AppConfig,
    srv: &EmbyServerConfig,
    req: &EmbyAuditRequest,
) -> Result<EmbyAuditReport> {
    let sample_limit = req.sample_limit.min(AUDIT_MAX_SAMPLE_LIMIT);
    let timeout_ms = req
        .timeout_ms
        .clamp(AUDIT_MIN_TIMEOUT_MS, AUDIT_MAX_TIMEOUT_MS);

    let tasks = coord.db.list_tasks().await.unwrap_or_default();
    let raw_roots = collect_audit_candidate_roots(cfg, &tasks, req.task_id.as_deref())?;
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let data_dir = coord.db.data_dir().map(Path::to_path_buf);

    let scoped_roots = tokio::task::spawn_blocking({
        let data_dir = data_dir.clone();
        let allowed_roots = allowed_roots.clone();
        move || resolve_confined_audit_roots(&raw_roots, data_dir.as_deref(), &allowed_roots)
    })
    .await
    .map_err(|e| anyhow::anyhow!("审计目录解析失败: {}", e))?;

    let server_items =
        server_items::fetch_server_strm_items(dispatcher, srv, req.library_id.as_deref()).await?;

    let local_scan_res =
        local_scan::scan_local_strms(coord, scoped_roots.clone(), data_dir, allowed_roots).await?;

    let mut local_path_set = PathLookupSet::new();
    for item in &local_scan_res.valid_strms {
        local_path_set.insert(norm_slash_path(&item.local_path));
    }
    for inv in &local_scan_res.invalid_strms {
        local_path_set.insert(norm_slash_path(&inv.local_path));
    }

    let filter_by_roots = req.task_id.as_deref().is_some_and(|s| !s.trim().is_empty());
    let mut server_local_set = PathLookupSet::new();
    let mut ghost_server_items = Vec::new();
    let mut scoped_server_count = 0usize;

    for item in &server_items {
        if filter_by_roots && !path_within_any_root(&item.mapped_local_path, &scoped_roots) {
            continue;
        }
        scoped_server_count += 1;
        let norm_mapped = norm_slash_path(&item.mapped_local_path);
        server_local_set.insert(&norm_mapped);
        if !local_path_set.contains(&norm_mapped) && ghost_server_items.len() < MAX_REPORT_ITEMS {
            ghost_server_items.push(AuditGhostItem {
                item_id: item.item_id.clone(),
                name: item.name.clone(),
                server_path: item.server_path.clone(),
                mapped_local_path: item.mapped_local_path.clone(),
            });
        }
    }

    let mut unindexed_local_strms = Vec::new();
    for local_item in &local_scan_res.valid_strms {
        let norm_local = norm_slash_path(&local_item.local_path);
        if !server_local_set.contains(&norm_local) && unindexed_local_strms.len() < MAX_REPORT_ITEMS
        {
            unindexed_local_strms.push(AuditUnindexedStrm {
                local_path: local_item.local_path.clone(),
                mapped_server_path: apply_prefix_rules(&local_item.local_path, &srv.path_mappings),
                target_url: local_item.http_target_url.clone(),
            });
        }
    }

    let (probe_summary, dead_302_samples) = if req.check_302 && sample_limit > 0 {
        let candidates: Vec<(String, String)> = local_scan_res
            .valid_strms
            .iter()
            .filter_map(|item| {
                item.http_target_url
                    .as_ref()
                    .map(|url| (item.local_path.clone(), url.clone()))
            })
            .take(sample_limit)
            .collect();
        probe_302::run_302_probes(dispatcher, candidates, sample_limit, timeout_ms).await?
    } else {
        (
            AuditProbeSummary {
                enabled: req.check_302,
                sample_limit,
                timeout_ms,
                ..Default::default()
            },
            Vec::new(),
        )
    };

    Ok(EmbyAuditReport {
        server_id: srv.id.clone(),
        server_name: srv.name.clone(),
        server_type: srv.server_type,
        scanned_roots: scoped_roots
            .iter()
            .map(|r| path_to_display_slash(r))
            .collect(),
        server_item_count: scoped_server_count,
        local_strm_count: local_scan_res.valid_strms.len() + local_scan_res.invalid_strms.len(),
        ghost_server_items,
        unindexed_local_strms,
        invalid_strm_files: local_scan_res
            .invalid_strms
            .into_iter()
            .take(MAX_REPORT_ITEMS)
            .collect(),
        probe_summary,
        dead_302_samples,
    })
}
