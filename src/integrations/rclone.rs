use crate::models::{RcloneTarget, RegexMappingRule};
use crate::outbound::truncate_body_for_log;
use crate::path_utils::AncestorPrefixSet;
use anyhow::{bail, Result};
use futures::stream::{self, StreamExt};
use serde_json::json;
use std::collections::{HashMap, HashSet};

use super::http::{
    clamp_timeout_secs, classify_reqwest_error, drain_and_discard, join_url, read_bounded_text,
    send_measured_deferred, validate_target_url, IntegrationOutcome, IntegrationTarget,
    MAX_CONTROL_RESPONSE_BYTES, MAX_DRAIN_BYTES,
};
use super::mapping::{
    compile_regex_rules, parent_dir_str, CompiledPathMappings, CompiledRegexRule,
};
use super::IntegrationDispatcher;

pub const MAX_RCLONE_REFRESH_DIRS: usize = 40;
pub const MAX_CONCURRENT_RCLONE_TARGETS: usize = 8;

fn redact_rclone_secret(raw: &str, password: &str) -> String {
    let trimmed = password.trim();
    if trimmed.is_empty() {
        raw.to_string()
    } else {
        raw.replace(trimmed, "***")
    }
}

fn inspect_rclone_json_body(body: &str, password: &str) -> std::result::Result<(), String> {
    if body.trim().is_empty() {
        return Ok(());
    }
    let val: serde_json::Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(_) => {
            return Err(redact_rclone_secret(
                &format!("invalid JSON: {}", truncate_body_for_log(body, 128)),
                password,
            ));
        }
    };
    if let Some(err_msg) = val
        .get("error")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Err(redact_rclone_secret(
            &truncate_body_for_log(err_msg, 160),
            password,
        ));
    }
    if let Some(result_map) = val.get("result").and_then(|v| v.as_object()) {
        let mut failed = Vec::new();
        for (path, status_val) in result_map {
            let status_str = status_val.as_str().unwrap_or_default();
            if status_str != "OK" {
                let detail = if status_str.is_empty() {
                    status_val.to_string()
                } else {
                    status_str.to_string()
                };
                failed.push(format!("{}={}", path, detail));
            }
        }
        if !failed.is_empty() {
            failed.sort();
            return Err(redact_rclone_secret(
                &truncate_body_for_log(&failed.join(", "), 160),
                password,
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RcloneRefreshHint {
    pub path: String,
    pub is_dir: bool,
    pub is_deleted: bool,
}

pub(super) fn plan_rclone_refreshes(
    shared_regex: &[RegexMappingRule],
    target: &RcloneTarget,
    hints: &[RcloneRefreshHint],
) -> Vec<(String, bool)> {
    let compiled_shared = compile_regex_rules(shared_regex);
    plan_rclone_refreshes_with_compiled(&compiled_shared, !shared_regex.is_empty(), target, hints)
}

fn plan_rclone_refreshes_with_compiled(
    shared_regex: &[CompiledRegexRule],
    has_shared_regex: bool,
    target: &RcloneTarget,
    hints: &[RcloneRefreshHint],
) -> Vec<(String, bool)> {
    let has_mapping_rules =
        has_shared_regex || !target.regex_mappings.is_empty() || !target.mappings.is_empty();
    let compiled_target = CompiledPathMappings::compile(&target.regex_mappings, &target.mappings);
    let mut by_dir: HashMap<String, bool> = HashMap::new();
    for h in hints {
        let (mapped, matched) = compiled_target.apply(&h.path, shared_regex);
        // Multi-drive safety: when mapping rules are configured on this Rclone target/shared set,
        // skip paths that did not match any mapping rule so foreign-drive paths are never refreshed.
        if has_mapping_rules && !matched {
            continue;
        }
        let parent = parent_dir_str(&mapped).trim_matches('/').to_string();
        // Refresh parent directory non-recursively so large library roots never trigger full recursive walks
        by_dir.entry(parent).or_insert(false);

        // For alive/moved-in directories, recursively refresh only nested show/season subtrees
        // (depth >= 2, i.e., contains '/'). Shallow top-level library roots (e.g. "Anime", "Movie")
        // stay non-recursive to prevent accidental whole-library VFS scans.
        if h.is_dir && !h.is_deleted {
            let self_dir = mapped.trim_matches('/').to_string();
            if !self_dir.is_empty() {
                if self_dir.contains('/') {
                    by_dir.insert(self_dir, true);
                } else {
                    by_dir.entry(self_dir).or_insert(false);
                }
            }
        }
    }

    let mut recursive_dirs: Vec<String> = by_dir
        .iter()
        .filter(|&(_, &rec)| rec)
        .map(|(d, _)| d.clone())
        .collect();
    recursive_dirs.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));

    let mut kept_recursive: Vec<String> = Vec::new();
    let mut kept_recursive_ancestors = AncestorPrefixSet::new_relative_root();
    for d in recursive_dirs {
        if !kept_recursive_ancestors.has_strict_ancestor(&d) {
            kept_recursive_ancestors.insert(&d);
            kept_recursive.push(d);
        }
    }

    let mut non_rec: Vec<String> = by_dir
        .into_iter()
        .filter_map(|(d, rec)| (!rec).then_some(d))
        .filter(|d| !kept_recursive_ancestors.has_ancestor_or_self(d))
        .collect();

    // If a massive cross-directory storm produces too many non-recursive directories,
    // fold >= 3 sibling directories under the same non-empty parent into that parent.
    if kept_recursive.len() + non_rec.len() > MAX_RCLONE_REFRESH_DIRS {
        let mut by_parent: HashMap<String, Vec<String>> = HashMap::new();
        for d in non_rec {
            let p = parent_dir_str(&d).trim_matches('/').to_string();
            by_parent.entry(p).or_default().push(d);
        }
        let mut folded = HashSet::new();
        for (p, children) in by_parent {
            if !p.is_empty() && children.len() >= 3 {
                folded.insert(p);
            } else {
                for c in children {
                    folded.insert(c);
                }
            }
        }
        non_rec = folded.into_iter().collect();
    }

    let mut out: Vec<(String, bool)> = kept_recursive.iter().map(|d| (d.clone(), true)).collect();
    non_rec.sort();
    for d in non_rec {
        out.push((d, false));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));

    // Hard cap to prevent unbounded Rclone RC flooding while holding drive_lock
    if out.len() > MAX_RCLONE_REFRESH_DIRS {
        out.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| a.0.matches('/').count().cmp(&b.0.matches('/').count()))
                .then_with(|| a.0.cmp(&b.0))
        });
        out.truncate(MAX_RCLONE_REFRESH_DIRS);
        out.sort_by(|a, b| a.0.cmp(&b.0));
    }
    out
}

pub(super) async fn notify_rclone(
    dispatcher: &IntegrationDispatcher,
    shared_regex: &[RegexMappingRule],
    targets: &[RcloneTarget],
    hints: &[RcloneRefreshHint],
    force_sync_wait: bool,
) -> Vec<String> {
    if hints.is_empty() {
        return Vec::new();
    }
    let compiled_shared_regex = compile_regex_rules(shared_regex);
    let has_shared_regex = !shared_regex.is_empty();
    let target_jobs: Vec<(RcloneTarget, Vec<(String, bool)>)> = targets
        .iter()
        .filter(|t| t.enabled && !t.host.trim().is_empty())
        .filter_map(|target| {
            let planned = plan_rclone_refreshes_with_compiled(
                &compiled_shared_regex,
                has_shared_regex,
                target,
                hints,
            );
            (!planned.is_empty()).then(|| (target.clone(), planned))
        })
        .collect();
    if target_jobs.is_empty() {
        return Vec::new();
    }

    let mut per_target_logs: Vec<(usize, Vec<String>)> =
        stream::iter(target_jobs.into_iter().enumerate())
            .map(|(target_idx, (target, planned))| async move {
                let sync_mode = force_sync_wait || target.wait_sync;
                let ep = if target.endpoint.trim().is_empty() {
                    "/vfs/refresh"
                } else {
                    target.endpoint.trim()
                };
                let base_ep = join_url(&target.host, ep);
                let url = if sync_mode || base_ep.contains("_async=") {
                    base_ep
                } else if base_ep.contains('?') {
                    format!("{}&_async=true", base_ep)
                } else {
                    format!("{}?_async=true", base_ep)
                };
                if let Err(e) = validate_target_url(dispatcher, IntegrationTarget::Rclone, &url) {
                    return (
                        target_idx,
                        vec![format!("Rclone [{}] URL 校验失败: {}", target.name, e)],
                    );
                }

                let timeout = clamp_timeout_secs(target.timeout_seconds, 5, 180);
                let client = dispatcher.lan_client.clone();
                let t_name = target.name.clone();
                let t_user = target.username.clone();
                let t_pass = target.password.clone();
                let target_logs: Vec<String> = stream::iter(planned)
                    .map(|(dir, recursive)| {
                        let client = client.clone();
                        let url = url.clone();
                        let t_name = t_name.clone();
                        let t_user = t_user.clone();
                        let t_pass = t_pass.clone();
                        async move {
                            let mut req = client.post(&url).timeout(timeout).json(&json!({
                                "dir": dir,
                                "recursive": if recursive { "true" } else { "false" }
                            }));
                            if !t_user.is_empty() {
                                req = req.basic_auth(&t_user, Some(&t_pass));
                            }
                            match send_measured_deferred(IntegrationTarget::Rclone, req).await {
                                Ok((r, mut pending_metric)) if r.status().is_success() => {
                                    let status = r.status();
                                    let body = match read_bounded_text(
                                        r,
                                        MAX_CONTROL_RESPONSE_BYTES,
                                    )
                                    .await
                                    {
                                        Ok(text) => text,
                                        Err(e) => {
                                            if let Some(m) = pending_metric.take() {
                                                m.record(classify_reqwest_error(&e));
                                            }
                                            return format!("Rclone [{}] 请求异常: {}", t_name, e);
                                        }
                                    };
                                    if let Err(detail) = inspect_rclone_json_body(&body, &t_pass) {
                                        if let Some(m) = pending_metric.take() {
                                            m.record(IntegrationOutcome::AppError);
                                        }
                                        tracing::warn!(
                                            target_name = %t_name,
                                            status = status.as_u16(),
                                            dir = %dir,
                                            detail = %detail,
                                            "Rclone refresh returned application error on HTTP 2xx"
                                        );
                                        return format!(
                                            "Rclone [{}] 刷新失败 dir='{}': {}",
                                            t_name, dir, detail
                                        );
                                    }
                                    if let Some(m) = pending_metric.take() {
                                        m.record(IntegrationOutcome::Success);
                                    }
                                    format!(
                                        "Rclone [{}] 刷新成功 dir='{}' (recursive={}, sync={})",
                                        t_name, dir, recursive, sync_mode
                                    )
                                }
                                Ok((r, _)) => {
                                    let status = r.status();
                                    drain_and_discard(r, MAX_DRAIN_BYTES).await;
                                    format!("Rclone [{}] HTTP {} dir='{}'", t_name, status, dir)
                                }
                                Err(e) => {
                                    format!("Rclone [{}] 请求异常: {}", t_name, e.without_url())
                                }
                            }
                        }
                    })
                    .buffer_unordered(4)
                    .collect()
                    .await;
                (target_idx, target_logs)
            })
            .buffer_unordered(MAX_CONCURRENT_RCLONE_TARGETS)
            .collect()
            .await;

    per_target_logs.sort_by_key(|(idx, _)| *idx);
    per_target_logs
        .into_iter()
        .flat_map(|(_, target_logs)| target_logs)
        .collect()
}

pub(super) async fn full_refresh_rclone_targets(
    dispatcher: &IntegrationDispatcher,
    targets: &[RcloneTarget],
) -> Vec<String> {
    let active: Vec<RcloneTarget> = targets.iter().filter(|r| r.enabled).cloned().collect();
    if active.is_empty() {
        return Vec::new();
    }
    stream::iter(active)
        .map(|rc| async move {
            match test_or_full_refresh_rclone(dispatcher, &rc, true).await {
                Ok(m) => m,
                Err(e) => format!("Rclone [{}] 失败: {}", rc.name, e),
            }
        })
        .buffered(MAX_CONCURRENT_RCLONE_TARGETS)
        .collect()
        .await
}

pub(super) async fn test_or_full_refresh_rclone(
    dispatcher: &IntegrationDispatcher,
    target: &RcloneTarget,
    full_refresh: bool,
) -> Result<String> {
    let ep = if full_refresh {
        if target.endpoint.trim().is_empty() {
            "/vfs/refresh"
        } else {
            target.endpoint.trim()
        }
    } else {
        "/rc/noop"
    };
    let url = join_url(&target.host, ep);
    validate_target_url(dispatcher, IntegrationTarget::Rclone, &url)?;
    let payload = if full_refresh {
        json!({ "dir": "", "recursive": "true", "_async": true })
    } else {
        json!({ "ping": "strmflow" })
    };
    let mut req = dispatcher
        .lan_client
        .post(&url)
        .timeout(clamp_timeout_secs(target.timeout_seconds, 5, 120))
        .json(&payload);
    if !target.username.is_empty() {
        req = req.basic_auth(&target.username, Some(&target.password));
    }
    let (resp, mut pending_metric) = send_measured_deferred(IntegrationTarget::Rclone, req)
        .await
        .map_err(|e| e.without_url())?;
    let status = resp.status();
    let txt = match read_bounded_text(resp, MAX_CONTROL_RESPONSE_BYTES).await {
        Ok(text) => text,
        Err(e) => {
            if let Some(m) = pending_metric.take() {
                m.record(classify_reqwest_error(&e));
            }
            return Err(e.into());
        }
    };
    if !status.is_success() {
        tracing::warn!(
            target_name = %target.name,
            status = status.as_u16(),
            body_snippet = %redact_rclone_secret(&truncate_body_for_log(&txt, 256), &target.password),
            "Rclone request returned non-success status"
        );
        bail!(
            "Rclone [{}] 请求失败 (HTTP {})",
            target.name,
            status.as_u16()
        );
    }
    if let Err(detail) = inspect_rclone_json_body(&txt, &target.password) {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        tracing::warn!(
            target_name = %target.name,
            status = status.as_u16(),
            detail = %detail,
            "Rclone request returned application error on HTTP 2xx"
        );
        bail!("Rclone [{}] 返回错误: {}", target.name, detail);
    }
    if let Some(m) = pending_metric.take() {
        m.record(IntegrationOutcome::Success);
    }
    Ok(if full_refresh {
        format!("Rclone [{}] 已触发全盘强制刷新", target.name)
    } else {
        format!("Rclone [{}] RC 连通正常 ({})", target.name, status)
    })
}
