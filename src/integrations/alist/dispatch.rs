use super::super::http::{
    clamp_timeout_secs, drain_and_discard, join_url, send_measured_bounded_retry,
    validate_target_url, CancelSignal, IntegrationTarget, RetryPolicy, RetrySendError,
    MAX_DRAIN_BYTES,
};
use super::super::{DispatchReport, IntegrationDispatcher};
use super::plan::plan_alist_refreshes;
use super::response::evaluate_refresh_success_response;
use crate::job_control::JobControl;
use crate::models::AlistTarget;
use futures::stream::{self, StreamExt};
use serde_json::json;
use std::time::Duration;

pub const MAX_CONCURRENT_ALIST_TARGETS: usize = 8;
const MAX_CONCURRENT_ALIST_DIRS_PER_TARGET: usize = 4;

pub(in super::super) async fn notify_alist(
    dispatcher: &IntegrationDispatcher,
    targets: &[AlistTarget],
    cloud_full_paths: &[(String, bool)],
) -> Vec<String> {
    notify_alist_report(dispatcher, targets, cloud_full_paths)
        .await
        .into_logs()
}

pub(in super::super) async fn notify_alist_report(
    dispatcher: &IntegrationDispatcher,
    targets: &[AlistTarget],
    cloud_full_paths: &[(String, bool)],
) -> DispatchReport {
    notify_alist_report_with_control(dispatcher, targets, cloud_full_paths, None).await
}

pub(in super::super) async fn notify_alist_report_with_control(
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
                let target_report = refresh_alist_target(dispatcher, &target, dirs, ctrl).await;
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

struct AlistRefreshTargetCtx<'a> {
    url: String,
    timeout: Duration,
    name: &'a str,
    token: &'a str,
}

async fn refresh_alist_target(
    dispatcher: &IntegrationDispatcher,
    target: &AlistTarget,
    dirs: Vec<String>,
    ctrl: Option<&JobControl>,
) -> DispatchReport {
    let mut target_report = DispatchReport::default();
    let url = join_url(&target.host, "/api/fs/list");
    if let Err(e) = validate_target_url(dispatcher, IntegrationTarget::Alist, &url) {
        target_report.record_failure(format!("Alist [{}] URL 校验失败: {}", target.name, e));
        return target_report;
    }
    let ctx = AlistRefreshTargetCtx {
        url,
        timeout: clamp_timeout_secs(target.timeout_seconds, 5, 120),
        name: &target.name,
        token: target.token.trim(),
    };
    let dir_outcomes: Vec<(bool, String)> = stream::iter(dirs)
        .map(|dir| refresh_alist_dir(dispatcher, &ctx, dir, ctrl))
        .buffer_unordered(MAX_CONCURRENT_ALIST_DIRS_PER_TARGET)
        .collect()
        .await;
    for (ok, msg) in dir_outcomes {
        if ok {
            target_report.record_success(msg);
        } else {
            target_report.record_failure(msg);
        }
    }
    target_report
}

async fn refresh_alist_dir(
    dispatcher: &IntegrationDispatcher,
    ctx: &AlistRefreshTargetCtx<'_>,
    dir: String,
    ctrl: Option<&JobControl>,
) -> (bool, String) {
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
            let mut req = dispatcher
                .lan_client
                .post(&ctx.url)
                .timeout(ctx.timeout)
                .json(&payload);
            if !ctx.token.is_empty() {
                req = req.header("Authorization", ctx.token);
            }
            req
        },
    )
    .await;
    match send_res {
        Ok((r, pending_metric)) if r.status().is_success() => {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => (
                    false,
                    format!("Alist [{}] 刷新已取消 on '{}'", ctx.name, dir),
                ),
                outcome = evaluate_refresh_success_response(
                    r,
                    pending_metric,
                    ctx.name,
                    ctx.token,
                    &dir,
                ) => outcome,
            }
        }
        Ok((r, _)) => {
            let status = r.status();
            tokio::select! {
                biased;
                _ = cancel.cancelled() => {}
                _ = drain_and_discard(r, MAX_DRAIN_BYTES) => {}
            }
            (
                false,
                format!("Alist [{}] HTTP {} on '{}'", ctx.name, status, dir),
            )
        }
        Err(RetrySendError::Transport(e)) => (
            false,
            format!("Alist [{}] 异常: {}", ctx.name, e.without_url()),
        ),
        Err(RetrySendError::Cancelled) => (
            false,
            format!("Alist [{}] 刷新已取消 on '{}'", ctx.name, dir),
        ),
        Err(RetrySendError::CircuitOpen { .. }) => {
            (false, format!("Alist [{}] 暂时熔断 on '{}'", ctx.name, dir))
        }
    }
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
