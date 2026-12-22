use crate::job_control::JobControl;
use crate::models::AlistTarget;
use crate::outbound::truncate_body_for_log;
use anyhow::{bail, Result};
use futures::stream::{self, StreamExt};
use serde_json::json;
use std::collections::HashSet;
use std::time::Duration;

use super::http::{
    clamp_timeout_secs, classify_reqwest_error, drain_and_discard, join_url,
    outcome_for_body_error, read_bounded_json, read_bounded_text, send_measured_bounded_retry,
    send_measured_deferred, validate_target_url, CancelSignal, IntegrationOutcome,
    IntegrationTarget, RetryPolicy, RetrySendError, MAX_CONTROL_RESPONSE_BYTES, MAX_DRAIN_BYTES,
};
use super::mapping::{parent_dir_str, CompiledPathMappings};
use super::{DispatchReport, IntegrationDispatcher};

pub const MAX_ALIST_REFRESH_DIRS: usize = 40;
pub const MAX_CONCURRENT_ALIST_TARGETS: usize = 8;

fn redact_alist_secret(raw: &str, token: &str) -> String {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        raw.to_string()
    } else {
        raw.replace(trimmed, "***")
    }
}

fn check_alist_json_code(
    val: &serde_json::Value,
    token: &str,
) -> std::result::Result<(), (i64, String)> {
    if let Some(code) = val.get("code").and_then(|v| v.as_i64()) {
        if code != 200 {
            let msg = val
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let safe_msg = redact_alist_secret(&truncate_body_for_log(msg, 128), token);
            return Err((code, safe_msg));
        }
    }
    Ok(())
}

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
    notify_alist_report(dispatcher, targets, cloud_full_paths)
        .await
        .into_logs()
}

pub(super) async fn notify_alist_report(
    dispatcher: &IntegrationDispatcher,
    targets: &[AlistTarget],
    cloud_full_paths: &[(String, bool)],
) -> DispatchReport {
    notify_alist_report_with_control(dispatcher, targets, cloud_full_paths, None).await
}

pub(super) async fn notify_alist_report_with_control(
    dispatcher: &IntegrationDispatcher,
    targets: &[AlistTarget],
    cloud_full_paths: &[(String, bool)],
    ctrl: Option<&JobControl>,
) -> DispatchReport {
    if cloud_full_paths.is_empty() {
        return DispatchReport::default();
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
        return DispatchReport::default();
    }

    let mut per_target_reports: Vec<(usize, DispatchReport)> =
        stream::iter(target_jobs.into_iter().enumerate())
            .map(|(target_idx, (target, dirs))| async move {
                let mut target_report = DispatchReport::default();
                let url = join_url(&target.host, "/api/fs/list");
                if let Err(e) = validate_target_url(dispatcher, IntegrationTarget::Alist, &url) {
                    target_report.record_failure(format!(
                        "Alist [{}] URL 校验失败: {}",
                        target.name, e
                    ));
                    return (target_idx, target_report);
                }
                let timeout = clamp_timeout_secs(target.timeout_seconds, 5, 120);
                let client = dispatcher.lan_client.clone();
                let t_name = target.name.clone();
                let t_token = target.token.trim().to_string();
                let dir_outcomes: Vec<(bool, String)> = stream::iter(dirs)
                    .map(|dir| {
                        let client = client.clone();
                        let url = url.clone();
                        let t_name = t_name.clone();
                        let t_token = t_token.clone();
                        async move {
                            let payload = json!({
                                "path": dir,
                                "password": "",
                                "page": 1,
                                "per_page": 1,
                                "refresh": true
                            });
                            let mut cancel = CancelSignal::from_dispatcher(dispatcher, ctrl);
                            let send_res = send_measured_bounded_retry(
                                IntegrationTarget::Alist,
                                RetryPolicy::outbound_default(),
                                &mut cancel,
                                || {
                                    let mut req = client.post(&url).timeout(timeout).json(&payload);
                                    if !t_token.is_empty() {
                                        req = req.header("Authorization", &t_token);
                                    }
                                    req
                                },
                            )
                            .await;
                            match send_res {
                                Ok((r, mut pending_metric)) if r.status().is_success() => {
                                    let status = r.status();
                                    let body = match read_bounded_text(r, MAX_CONTROL_RESPONSE_BYTES)
                                        .await
                                    {
                                        Ok(text) => text,
                                        Err(e) => {
                                            if let Some(m) = pending_metric.take() {
                                                m.record(classify_reqwest_error(&e));
                                            }
                                            return (
                                                false,
                                                format!("Alist [{}] 异常: {}", t_name, e),
                                            );
                                        }
                                    };
                                    if !body.trim().is_empty() {
                                        let val: serde_json::Value = match serde_json::from_str(&body) {
                                            Ok(v) => v,
                                            Err(_) => {
                                                if let Some(m) = pending_metric.take() {
                                                    m.record(IntegrationOutcome::AppError);
                                                }
                                                tracing::warn!(
                                                    target_name = %t_name,
                                                    status = status.as_u16(),
                                                    body_snippet = %redact_alist_secret(&truncate_body_for_log(&body, 256), &t_token),
                                                    "Alist refresh returned non-JSON response"
                                                );
                                                return (
                                                    false,
                                                    format!(
                                                        "Alist [{}] 响应解析失败 on '{}'",
                                                        t_name, dir
                                                    ),
                                                );
                                            }
                                        };
                                        if let Err((code, safe_msg)) =
                                            check_alist_json_code(&val, &t_token)
                                        {
                                            if let Some(m) = pending_metric.take() {
                                                m.record(IntegrationOutcome::AppError);
                                            }
                                            tracing::warn!(
                                                target_name = %t_name,
                                                code,
                                                message = %safe_msg,
                                                "Alist refresh returned non-200 application code"
                                            );
                                            return (
                                                false,
                                                format!(
                                                    "Alist [{}] 刷新失败 (code={}) on '{}'",
                                                    t_name, code, dir
                                                ),
                                            );
                                        }
                                    }
                                    if let Some(m) = pending_metric.take() {
                                        m.record(IntegrationOutcome::Success);
                                    }
                                    (true, format!("Alist [{}] 刷新目录缓存 '{}'", t_name, dir))
                                }
                                Ok((r, _)) => {
                                    let status = r.status();
                                    drain_and_discard(r, MAX_DRAIN_BYTES).await;
                                    (
                                        false,
                                        format!("Alist [{}] HTTP {} on '{}'", t_name, status, dir),
                                    )
                                }
                                Err(RetrySendError::Transport(e)) => (
                                    false,
                                    format!("Alist [{}] 异常: {}", t_name, e.without_url()),
                                ),
                                Err(RetrySendError::Cancelled) => (
                                    false,
                                    format!("Alist [{}] 刷新已取消 on '{}'", t_name, dir),
                                ),
                                Err(RetrySendError::CircuitOpen { .. }) => (
                                    false,
                                    format!("Alist [{}] 暂时熔断 on '{}'", t_name, dir),
                                ),
                            }
                        }
                    })
                    .buffer_unordered(4)
                    .collect()
                    .await;
                for (ok, msg) in dir_outcomes {
                    if ok {
                        target_report.record_success(msg);
                    } else {
                        target_report.record_failure(msg);
                    }
                }
                (target_idx, target_report)
            })
            .buffer_unordered(MAX_CONCURRENT_ALIST_TARGETS)
            .collect()
            .await;

    per_target_reports.sort_by_key(|(idx, _)| *idx);
    let mut report = DispatchReport::default();
    for (_, target_report) in per_target_reports {
        report.merge(target_report);
    }
    report
}

impl IntegrationDispatcher {
    pub async fn notify_alist_report(
        &self,
        targets: &[AlistTarget],
        cloud_full_paths: &[(String, bool)],
    ) -> DispatchReport {
        notify_alist_report(self, targets, cloud_full_paths).await
    }

    pub async fn notify_alist_report_with_control(
        &self,
        targets: &[AlistTarget],
        cloud_full_paths: &[(String, bool)],
        ctrl: Option<&JobControl>,
    ) -> DispatchReport {
        notify_alist_report_with_control(self, targets, cloud_full_paths, ctrl).await
    }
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
    let (resp, mut pending_metric) = send_measured_deferred(IntegrationTarget::Alist, req)
        .await
        .map_err(|e| e.without_url())?;
    let status = resp.status();
    if !status.is_success() {
        let txt = read_bounded_text(resp, MAX_CONTROL_RESPONSE_BYTES)
            .await
            .unwrap_or_default();
        tracing::warn!(
            target_name = %target.name,
            status = status.as_u16(),
            body_snippet = %redact_alist_secret(&truncate_body_for_log(&txt, 256), &target.token),
            "Alist test returned non-success status"
        );
        bail!(
            "Alist [{}] 连接失败 (HTTP {})",
            target.name,
            status.as_u16()
        );
    }
    let val: serde_json::Value = match read_bounded_json(resp, MAX_CONTROL_RESPONSE_BYTES).await {
        Ok(v) => v,
        Err(e) => {
            if let Some(m) = pending_metric.take() {
                m.record(outcome_for_body_error(&e));
            }
            bail!("Alist [{}] 响应解析失败: {}", target.name, e);
        }
    };
    if let Err((code, safe_msg)) = check_alist_json_code(&val, &target.token) {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        tracing::warn!(
            target_name = %target.name,
            code,
            message = %safe_msg,
            "Alist test returned non-200 application code"
        );
        bail!("Alist [{}] 返回错误 (code {})", target.name, code);
    }
    if let Some(m) = pending_metric.take() {
        m.record(IntegrationOutcome::Success);
    }
    let ver = val
        .pointer("/data/version")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    Ok(format!("Alist [{}] 连接成功（版本: {}）", target.name, ver))
}
