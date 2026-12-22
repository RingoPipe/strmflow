use crate::job_control::JobControl;
use crate::models::{RcloneTarget, RegexMappingRule};
use crate::outbound::truncate_body_for_log;
use crate::path_utils::AncestorPrefixSet;
use anyhow::{bail, Result};
use futures::stream::{self, FuturesUnordered, StreamExt};
use serde_json::json;
use std::collections::{HashMap, HashSet};

use super::http::{
    circuit_breaker_target_key, clamp_timeout_secs, classify_reqwest_error, drain_and_discard,
    join_url, read_bounded_text, send_measured_deferred, send_measured_with_retry,
    validate_target_url, CancelSignal, IntegrationOutcome, IntegrationTarget, ResiliencePolicy,
    RetrySendError, MAX_CONTROL_RESPONSE_BYTES, MAX_DRAIN_BYTES,
};
use super::mapping::{
    compile_regex_rules, parent_dir_str, CompiledPathMappings, CompiledRegexRule,
};
use super::{DispatchReport, IntegrationDispatcher};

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

struct RcloneDirRequest<'a> {
    dispatcher: &'a IntegrationDispatcher,
    url: &'a str,
    timeout: std::time::Duration,
    target_name: &'a str,
    username: &'a str,
    password: &'a str,
    sync_mode: bool,
    ctrl: Option<&'a JobControl>,
}

enum DirRefreshOutcome {
    Success(String),
    Failure(String),
    CircuitOpen,
    Cancelled,
}

async fn refresh_single_rclone_dir(
    ctx: &RcloneDirRequest<'_>,
    dir: String,
    recursive: bool,
) -> DirRefreshOutcome {
    let payload = json!({
        "dir": dir,
        "recursive": if recursive { "true" } else { "false" }
    });
    let mut cancel = CancelSignal::from_dispatcher(ctx.dispatcher, ctx.ctrl);
    let send_res = send_measured_with_retry(
        ctx.dispatcher,
        IntegrationTarget::Rclone,
        ctx.url,
        ResiliencePolicy::rclone_default(),
        &mut cancel,
        || {
            let mut req = ctx
                .dispatcher
                .lan_client
                .post(ctx.url)
                .timeout(ctx.timeout)
                .json(&payload);
            if !ctx.username.is_empty() {
                req = req.basic_auth(ctx.username, Some(ctx.password));
            }
            req
        },
    )
    .await;

    match send_res {
        Ok((r, mut pending_metric)) if r.status().is_success() => {
            let status = r.status();
            let body = match read_bounded_text(r, MAX_CONTROL_RESPONSE_BYTES).await {
                Ok(text) => text,
                Err(e) => {
                    if let Some(m) = pending_metric.take() {
                        m.record(classify_reqwest_error(&e));
                    }
                    return DirRefreshOutcome::Failure(format!(
                        "Rclone [{}] 请求异常: {}",
                        ctx.target_name, e
                    ));
                }
            };
            if let Err(detail) = inspect_rclone_json_body(&body, ctx.password) {
                if let Some(m) = pending_metric.take() {
                    m.record(IntegrationOutcome::AppError);
                }
                tracing::warn!(
                    target_name = %ctx.target_name,
                    status = status.as_u16(),
                    dir = %dir,
                    detail = %detail,
                    "Rclone refresh returned application error on HTTP 2xx"
                );
                return DirRefreshOutcome::Failure(format!(
                    "Rclone [{}] 刷新失败 dir='{}' (应用层错误)",
                    ctx.target_name, dir
                ));
            }
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::Success);
            }
            DirRefreshOutcome::Success(format!(
                "Rclone [{}] 刷新成功 dir='{}' (recursive={}, sync={})",
                ctx.target_name, dir, recursive, ctx.sync_mode
            ))
        }
        Ok((r, _)) => {
            let status = r.status();
            drain_and_discard(r, MAX_DRAIN_BYTES).await;
            DirRefreshOutcome::Failure(format!(
                "Rclone [{}] HTTP {} dir='{}'",
                ctx.target_name, status, dir
            ))
        }
        Err(RetrySendError::Transport(e)) => DirRefreshOutcome::Failure(format!(
            "Rclone [{}] 请求异常: {}",
            ctx.target_name,
            e.without_url()
        )),
        Err(RetrySendError::CircuitOpen { .. }) => DirRefreshOutcome::CircuitOpen,
        Err(RetrySendError::Cancelled) => DirRefreshOutcome::Cancelled,
    }
}

async fn dispatch_rclone_target_batch(
    dispatcher: &IntegrationDispatcher,
    target: RcloneTarget,
    planned: Vec<(String, bool)>,
    force_sync_wait: bool,
    ctrl: Option<&JobControl>,
) -> DispatchReport {
    let mut target_report = DispatchReport::default();
    let mut cancel = CancelSignal::from_dispatcher(dispatcher, ctrl);
    if cancel.is_cancelled() {
        target_report.record_failure(format!(
            "Rclone [{}] 刷新已取消（跳过 {} 个目录）",
            target.name,
            planned.len()
        ));
        return target_report;
    }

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
        target_report.record_failure(format!("Rclone [{}] URL 校验失败: {}", target.name, e));
        return target_report;
    }

    let breaker_key = circuit_breaker_target_key(&url);
    if let Some(remaining) = dispatcher
        .circuit_breakers
        .is_open(IntegrationTarget::Rclone, &breaker_key)
    {
        target_report.record_failure(format!(
            "Rclone [{}] 熔断保护中，跳过 {} 个目录刷新 (剩余冷却 {}s)",
            target.name,
            planned.len(),
            remaining.as_secs().max(1)
        ));
        return target_report;
    }

    let timeout = clamp_timeout_secs(target.timeout_seconds, 5, 180);
    let req_ctx = RcloneDirRequest {
        dispatcher,
        url: &url,
        timeout,
        target_name: &target.name,
        username: &target.username,
        password: &target.password,
        sync_mode,
        ctrl,
    };

    let mut pending = planned.into_iter();
    let mut in_flight = FuturesUnordered::new();
    let mut cancelled = false;
    let mut breaker_opened = false;
    let mut circuit_open_skipped = 0usize;

    loop {
        while in_flight.len() < 4 && !cancelled && !breaker_opened {
            if cancel.is_cancelled() {
                cancelled = true;
                break;
            }
            if dispatcher
                .circuit_breakers
                .is_open(IntegrationTarget::Rclone, &breaker_key)
                .is_some()
            {
                breaker_opened = true;
                break;
            }
            let Some((dir, recursive)) = pending.next() else {
                break;
            };
            in_flight.push(refresh_single_rclone_dir(&req_ctx, dir, recursive));
        }

        if in_flight.is_empty() {
            break;
        }

        let outcome = tokio::select! {
            biased;
            _ = cancel.cancelled(), if !cancelled => {
                cancelled = true;
                in_flight.clear();
                break;
            }
            Some(res) = in_flight.next() => res,
        };
        match outcome {
            DirRefreshOutcome::Success(msg) => target_report.record_success(msg),
            DirRefreshOutcome::Failure(err) => target_report.record_failure(err),
            DirRefreshOutcome::CircuitOpen => {
                breaker_opened = true;
                circuit_open_skipped += 1;
            }
            DirRefreshOutcome::Cancelled => {
                cancelled = true;
                in_flight.clear();
                break;
            }
        }
    }

    let pending_skipped = pending.len();
    let breaker_skipped = pending_skipped + circuit_open_skipped;
    if cancelled && (pending_skipped > 0 || target_report.is_empty()) {
        target_report.record_failure(format!(
            "Rclone [{}] 刷新已取消（跳过 {} 个未执行目录）",
            target.name, pending_skipped
        ));
    } else if breaker_opened && (breaker_skipped > 0 || !target_report.has_failures()) {
        target_report.record_failure(format!(
            "Rclone [{}] 连续失败触发熔断，跳过剩余 {} 个目录刷新",
            target.name, breaker_skipped
        ));
    }
    target_report
}

pub(super) async fn notify_rclone_report_with_control(
    dispatcher: &IntegrationDispatcher,
    shared_regex: &[RegexMappingRule],
    targets: &[RcloneTarget],
    hints: &[RcloneRefreshHint],
    force_sync_wait: bool,
    ctrl: Option<&JobControl>,
) -> DispatchReport {
    if hints.is_empty() {
        return DispatchReport::default();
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
        return DispatchReport::default();
    }

    let mut per_target_reports: Vec<(usize, DispatchReport)> =
        stream::iter(target_jobs.into_iter().enumerate())
            .map(|(target_idx, (target, planned))| async move {
                let target_report = dispatch_rclone_target_batch(
                    dispatcher,
                    target,
                    planned,
                    force_sync_wait,
                    ctrl,
                )
                .await;
                (target_idx, target_report)
            })
            .buffer_unordered(MAX_CONCURRENT_RCLONE_TARGETS)
            .collect()
            .await;

    per_target_reports.sort_by_key(|(idx, _)| *idx);
    let mut report = DispatchReport::default();
    for (_, target_report) in per_target_reports {
        report.merge(target_report);
    }
    report
}

pub(super) async fn notify_rclone(
    dispatcher: &IntegrationDispatcher,
    shared_regex: &[RegexMappingRule],
    targets: &[RcloneTarget],
    hints: &[RcloneRefreshHint],
    force_sync_wait: bool,
) -> Vec<String> {
    notify_rclone_report_with_control(
        dispatcher,
        shared_regex,
        targets,
        hints,
        force_sync_wait,
        None,
    )
    .await
    .into_logs()
}

pub(super) async fn full_refresh_rclone_targets_report(
    dispatcher: &IntegrationDispatcher,
    targets: &[RcloneTarget],
) -> DispatchReport {
    let active: Vec<RcloneTarget> = targets.iter().filter(|r| r.enabled).cloned().collect();
    if active.is_empty() {
        return DispatchReport::default();
    }
    let outcomes: Vec<std::result::Result<String, String>> = stream::iter(active)
        .map(|rc| async move {
            let cancel = CancelSignal::from_dispatcher(dispatcher, None);
            if cancel.is_cancelled() {
                return Err(format!("Rclone [{}] 已取消", rc.name));
            }
            match test_or_full_refresh_rclone(dispatcher, &rc, true).await {
                Ok(m) => Ok(m),
                Err(e) => Err(format!("Rclone [{}] 失败: {}", rc.name, e)),
            }
        })
        .buffered(MAX_CONCURRENT_RCLONE_TARGETS)
        .collect()
        .await;
    let mut report = DispatchReport::default();
    for outcome in outcomes {
        match outcome {
            Ok(msg) => report.record_success(msg),
            Err(err) => report.record_failure(err),
        }
    }
    report
}

pub(super) async fn full_refresh_rclone_targets(
    dispatcher: &IntegrationDispatcher,
    targets: &[RcloneTarget],
) -> Vec<String> {
    full_refresh_rclone_targets_report(dispatcher, targets)
        .await
        .into_logs()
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
    let timeout = clamp_timeout_secs(target.timeout_seconds, 5, 120);
    let build_req = || {
        let mut req = dispatcher
            .lan_client
            .post(&url)
            .timeout(timeout)
            .json(&payload);
        if !target.username.is_empty() {
            req = req.basic_auth(&target.username, Some(&target.password));
        }
        req
    };
    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);
    let (resp, mut pending_metric) = if full_refresh {
        send_measured_with_retry(
            dispatcher,
            IntegrationTarget::Rclone,
            &url,
            ResiliencePolicy::rclone_default(),
            &mut cancel,
            build_req,
        )
        .await
        .map_err(|e| match e {
            RetrySendError::Transport(err) => anyhow::Error::new(err.without_url()),
            RetrySendError::CircuitOpen { retry_after } => anyhow::anyhow!(
                "Rclone [{}] 熔断保护中，请 {} 秒后重试",
                target.name,
                retry_after.as_secs().max(1)
            ),
            RetrySendError::Cancelled => anyhow::anyhow!("Rclone [{}] 请求已取消", target.name),
        })?
    } else {
        if cancel.is_cancelled() {
            bail!("Rclone [{}] 请求已取消", target.name);
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!("Rclone [{}] 请求已取消", target.name),
            res = send_measured_deferred(IntegrationTarget::Rclone, build_req()) => {
                res.map_err(|e| anyhow::Error::new(e.without_url()))?
            }
        }
    };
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
        bail!("Rclone [{}] 返回应用层错误", target.name);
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
