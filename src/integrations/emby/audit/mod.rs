mod local_scan;
mod probe_302;
mod server_items;

#[cfg(test)]
mod tests;

use crate::integrations::mapping::apply_prefix_rules;
use crate::integrations::IntegrationDispatcher;
use crate::models::{EmbyServerConfig, MediaServerType};
use crate::path_confinement::{
    path_to_display_slash, resolve_allowed_target_path_with_roots_for_data_dir,
};
use crate::path_utils::{norm_slash_path, PathLookupSet};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub use local_scan::{scan_local_strms_sync, LocalStrmScanResult};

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

#[derive(Debug, Clone)]
pub struct ScopedAuditRoot {
    pub logical_root: PathBuf,
    pub canonical_root: PathBuf,
}

fn is_sensitive_query_key(key: &str) -> bool {
    matches!(
        key.trim().to_ascii_lowercase().as_str(),
        "sign"
            | "signature"
            | "sig"
            | "token"
            | "access_token"
            | "auth"
            | "authorization"
            | "api_key"
            | "apikey"
            | "key"
            | "secret"
            | "password"
            | "passwd"
            | "pwd"
            | "credential"
            | "x-amz-signature"
            | "x-amz-credential"
            | "x-amz-security-token"
            | "x-oss-signature"
    )
}

pub(super) fn sanitize_audit_target_url(raw: &str) -> String {
    let Ok(mut parsed) = reqwest::Url::parse(raw) else {
        return raw.to_string();
    };
    if !parsed.username().is_empty() {
        let _ = parsed.set_username("");
    }
    if parsed.password().is_some() {
        let _ = parsed.set_password(None);
    }
    if parsed.query().is_some() {
        let kept: Vec<(String, String)> = parsed
            .query_pairs()
            .filter(|(k, _)| !is_sensitive_query_key(k))
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        if kept.is_empty() {
            parsed.set_query(None);
        } else {
            let mut pairs = parsed.query_pairs_mut();
            pairs.clear();
            for (k, v) in kept {
                pairs.append_pair(&k, &v);
            }
        }
    }
    parsed.to_string()
}

pub fn resolve_confined_audit_roots(
    raw_roots: &[PathBuf],
    data_dir: Option<&Path>,
    allowed_roots: &[PathBuf],
) -> Vec<ScopedAuditRoot> {
    let mut resolved: Vec<ScopedAuditRoot> = Vec::new();
    for raw in raw_roots {
        let raw_str = raw.to_string_lossy();
        let trimmed = raw_str.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(canon) =
            resolve_allowed_target_path_with_roots_for_data_dir(data_dir, trimmed, allowed_roots)
        {
            if canon.is_dir()
                && !resolved
                    .iter()
                    .any(|r| crate::path_utils::path_eq(&r.canonical_root, &canon))
            {
                let logical_candidate = PathBuf::from(trimmed);
                let logical_root = if logical_candidate.is_absolute() {
                    logical_candidate
                } else {
                    canon.clone()
                };
                resolved.push(ScopedAuditRoot {
                    logical_root,
                    canonical_root: canon,
                });
            }
        }
    }
    resolved
}

fn path_matches_root_norm(normalized: &str, root_norm: &str) -> bool {
    crate::path_utils::is_strict_descendant_path(normalized, root_norm)
        || normalized.eq_ignore_ascii_case(root_norm)
}

fn path_within_any_root(path_str: &str, roots: &[ScopedAuditRoot]) -> bool {
    if roots.is_empty() {
        return false;
    }
    let normalized = norm_slash_path(path_str);
    roots.iter().any(|root| {
        let logical_norm = norm_slash_path(&path_to_display_slash(&root.logical_root));
        if path_matches_root_norm(&normalized, &logical_norm) {
            return true;
        }
        let canon_norm = norm_slash_path(&path_to_display_slash(&root.canonical_root));
        canon_norm != logical_norm && path_matches_root_norm(&normalized, &canon_norm)
    })
}

fn normalize_to_logical_root(path_str: &str, roots: &[ScopedAuditRoot]) -> String {
    let normalized = norm_slash_path(path_str);
    for root in roots {
        let logical_norm = norm_slash_path(&path_to_display_slash(&root.logical_root));
        let canon_norm = norm_slash_path(&path_to_display_slash(&root.canonical_root));
        if canon_norm == logical_norm {
            continue;
        }
        if normalized.eq_ignore_ascii_case(&canon_norm) {
            return logical_norm;
        }
        if crate::path_utils::is_strict_descendant_path(&normalized, &canon_norm)
            && normalized.is_char_boundary(canon_norm.len())
        {
            return format!("{}{}", logical_norm, &normalized[canon_norm.len()..]);
        }
    }
    normalized
}

pub async fn audit_emby_library(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
    req: &EmbyAuditRequest,
    scoped_roots: Vec<ScopedAuditRoot>,
    local_scan_res: LocalStrmScanResult,
) -> Result<EmbyAuditReport> {
    let sample_limit = req.sample_limit.min(AUDIT_MAX_SAMPLE_LIMIT);
    let timeout_ms = req
        .timeout_ms
        .clamp(AUDIT_MIN_TIMEOUT_MS, AUDIT_MAX_TIMEOUT_MS);

    let server_items =
        server_items::fetch_server_strm_items(dispatcher, srv, req.library_id.as_deref()).await?;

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
        let norm_mapped = normalize_to_logical_root(&item.mapped_local_path, &scoped_roots);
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
                target_url: local_item
                    .http_target_url
                    .as_deref()
                    .map(sanitize_audit_target_url),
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
            .map(|r| path_to_display_slash(&r.logical_root))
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
