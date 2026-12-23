use super::super::super::http::{
    circuit_breaker_target_key, clamp_timeout_secs, validate_target_url, CancelSignal,
    IntegrationTarget,
};
use super::super::super::mapping::compile_regex_rules;
use super::super::super::{DispatchReport, IntegrationDispatcher};
use super::super::plan::{plan_rclone_refreshes_with_compiled, RcloneRefreshHint};
use super::request::{build_rclone_refresh_url, refresh_single_rclone_dir};
use super::response::DirRefreshOutcome;
use super::{RcloneDirRequest, MAX_CONCURRENT_RCLONE_TARGETS};
use crate::job_control::JobControl;
use crate::models::{RcloneTarget, RegexMappingRule};
use futures::stream::{self, FuturesUnordered, StreamExt};

const MAX_CONCURRENT_DIRS_PER_TARGET: usize = 4;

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
    let url = build_rclone_refresh_url(&target.host, &target.endpoint, sync_mode);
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
        while in_flight.len() < MAX_CONCURRENT_DIRS_PER_TARGET && !cancelled && !breaker_opened {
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

pub(in super::super::super) async fn notify_rclone_report_with_control(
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

pub(in super::super::super) async fn notify_rclone(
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
