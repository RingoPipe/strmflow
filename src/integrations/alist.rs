use crate::models::AlistTarget;
use crate::outbound::truncate_body_for_log;
use anyhow::{bail, Result};
use futures::stream::{self, StreamExt};
use serde_json::json;
use std::collections::HashSet;
use std::time::Duration;

use super::http::{
    clamp_timeout_secs, join_url, send_measured, validate_target_url, IntegrationTarget,
};
use super::mapping::{parent_dir_str, CompiledPathMappings};
use super::IntegrationDispatcher;

pub const MAX_ALIST_REFRESH_DIRS: usize = 40;
pub const MAX_CONCURRENT_ALIST_TARGETS: usize = 8;

pub(super) fn plan_alist_refreshes(
    target: &AlistTarget,
    cloud_full_paths: &[(String, bool)],
) -> Vec<String> {
    let has_mapping_rules = !target.regex_mappings.is_empty() || !target.mappings.is_empty();
    let compiled = CompiledPathMappings::compile(&target.regex_mappings, &target.mappings);
    let mut dirs = HashSet::new();
    for (cp, is_dir) in cloud_full_paths {
        let (mapped, matched) = compiled.apply(cp, &[]);
        if has_mapping_rules && !matched {
            continue;
        }
        let mut parent = parent_dir_str(&mapped);
        if !parent.starts_with('/') {
            parent = format!("/{}", parent);
        }
        dirs.insert(parent);
        if *is_dir {
            let mut self_dir = mapped.trim_end_matches('/').to_string();
            if !self_dir.starts_with('/') {
                self_dir = format!("/{}", self_dir);
            }
            if self_dir != "/" {
                dirs.insert(self_dir);
            }
        }
    }
    let mut out: Vec<String> = dirs.into_iter().collect();
    out.sort_by(|a, b| {
        a.matches('/')
            .count()
            .cmp(&b.matches('/').count())
            .then_with(|| a.cmp(b))
    });
    if out.len() > MAX_ALIST_REFRESH_DIRS {
        out.truncate(MAX_ALIST_REFRESH_DIRS);
    }
    out.sort();
    out
}

pub(super) async fn notify_alist(
    dispatcher: &IntegrationDispatcher,
    targets: &[AlistTarget],
    cloud_full_paths: &[(String, bool)],
) -> Vec<String> {
    if cloud_full_paths.is_empty() {
        return Vec::new();
    }
    let target_jobs: Vec<(AlistTarget, Vec<String>)> = targets
        .iter()
        .filter(|t| t.enabled && !t.host.trim().is_empty())
        .filter_map(|target| {
            let dirs = plan_alist_refreshes(target, cloud_full_paths);
            (!dirs.is_empty()).then(|| (target.clone(), dirs))
        })
        .collect();
    if target_jobs.is_empty() {
        return Vec::new();
    }

    let mut per_target_logs: Vec<(usize, Vec<String>)> =
        stream::iter(target_jobs.into_iter().enumerate())
            .map(|(target_idx, (target, dirs))| async move {
                let url = join_url(&target.host, "/api/fs/list");
                if let Err(e) = validate_target_url(dispatcher, IntegrationTarget::Alist, &url) {
                    return (
                        target_idx,
                        vec![format!("Alist [{}] URL 校验失败: {}", target.name, e)],
                    );
                }
                let timeout = clamp_timeout_secs(target.timeout_seconds, 5, 120);
                let client = dispatcher.lan_client.clone();
                let t_name = target.name.clone();
                let t_token = target.token.trim().to_string();
                let target_logs: Vec<String> = stream::iter(dirs)
                    .map(|dir| {
                        let client = client.clone();
                        let url = url.clone();
                        let t_name = t_name.clone();
                        let t_token = t_token.clone();
                        async move {
                            let mut req = client.post(&url).timeout(timeout).json(&json!({
                                "path": dir,
                                "password": "",
                                "page": 1,
                                "per_page": 1,
                                "refresh": true
                            }));
                            if !t_token.is_empty() {
                                req = req.header("Authorization", &t_token);
                            }
                            match send_measured(IntegrationTarget::Alist, req).await {
                                Ok(r) if r.status().is_success() => {
                                    format!("Alist [{}] 刷新目录缓存 '{}'", t_name, dir)
                                }
                                Ok(r) => {
                                    format!("Alist [{}] HTTP {} on '{}'", t_name, r.status(), dir)
                                }
                                Err(e) => format!("Alist [{}] 异常: {}", t_name, e.without_url()),
                            }
                        }
                    })
                    .buffer_unordered(4)
                    .collect()
                    .await;
                (target_idx, target_logs)
            })
            .buffer_unordered(MAX_CONCURRENT_ALIST_TARGETS)
            .collect()
            .await;

    per_target_logs.sort_by_key(|(idx, _)| *idx);
    per_target_logs
        .into_iter()
        .flat_map(|(_, target_logs)| target_logs)
        .collect()
}

pub(super) async fn test_alist(
    dispatcher: &IntegrationDispatcher,
    target: &AlistTarget,
) -> Result<String> {
    let url = join_url(&target.host, "/api/public/settings");
    validate_target_url(dispatcher, IntegrationTarget::Alist, &url)?;
    let req = dispatcher
        .lan_client
        .get(&url)
        .timeout(Duration::from_secs(15));
    let resp = send_measured(IntegrationTarget::Alist, req)
        .await
        .map_err(|e| e.without_url())?;
    let status = resp.status();
    if !status.is_success() {
        let txt = resp.text().await.unwrap_or_default();
        tracing::warn!(
            target_name = %target.name,
            status = status.as_u16(),
            body_snippet = %truncate_body_for_log(&txt, 256),
            "Alist test returned non-success status"
        );
        bail!(
            "Alist [{}] 连接失败 (HTTP {})",
            target.name,
            status.as_u16()
        );
    }
    let val: serde_json::Value = resp.json().await.unwrap_or_default();
    let ver = val
        .pointer("/data/version")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    Ok(format!("Alist [{}] 连接成功（版本: {}）", target.name, ver))
}
