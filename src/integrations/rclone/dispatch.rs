use super::super::http::{
    circuit_breaker_target_key, clamp_timeout_secs, classify_reqwest_error, drain_and_discard,
    join_url, read_bounded_text, send_measured_with_retry, validate_target_url, CancelSignal,
    IntegrationOutcome, IntegrationTarget, ResiliencePolicy, RetrySendError,
    MAX_CONTROL_RESPONSE_BYTES, MAX_DRAIN_BYTES,
};
use super::super::mapping::compile_regex_rules;
use super::super::{DispatchReport, IntegrationDispatcher};
use super::plan::{plan_rclone_refreshes_with_compiled, RcloneRefreshHint};
use super::response::inspect_rclone_json_body;
use crate::job_control::JobControl;
use crate::models::{RcloneTarget, RegexMappingRule};
use futures::stream::{self, FuturesUnordered, StreamExt};
use serde_json::json;

pub const MAX_CONCURRENT_RCLONE_TARGETS: usize = 8;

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

pub(in super::super) async fn notify_rclone_report_with_control(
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

pub(in super::super) async fn notify_rclone(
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
