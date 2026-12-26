use super::{
    sanitize_audit_target_url, AuditProbeCategory, AuditProbeSample, AuditProbeSummary,
    AUDIT_CONSECUTIVE_429_ABORT, AUDIT_MAX_CONCURRENCY, AUDIT_MAX_SAMPLE_LIMIT,
    AUDIT_MAX_TIMEOUT_MS, AUDIT_MIN_TIMEOUT_MS,
};
use crate::integrations::http::{validate_target_url, CancelSignal, IntegrationTarget};
use crate::integrations::IntegrationDispatcher;
use crate::outbound::ValidatingDnsResolver;
use anyhow::Result;
use futures::stream::{self, StreamExt};
use reqwest::Client;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn build_probe_client(dispatcher: &IntegrationDispatcher, timeout: Duration) -> Result<Client> {
    let resolver = Arc::new(ValidatingDnsResolver::new(
        dispatcher.outbound_policy.clone(),
    ));
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(resolver)
        .connect_timeout(timeout)
        .timeout(timeout)
        .user_agent("StrmFlow-AuditProbe/1.0")
        .build()?;
    Ok(client)
}

async fn probe_single_target(
    dispatcher: &IntegrationDispatcher,
    client: &Client,
    local_path: String,
    target_url: String,
    consecutive_429: &AtomicUsize,
    aborted: &AtomicBool,
) -> Option<AuditProbeSample> {
    if aborted.load(Ordering::Acquire) {
        return None;
    }
    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);
    if cancel.is_cancelled() {
        return None;
    }
    let sanitized_url = sanitize_audit_target_url(&target_url);
    if let Err(err) = validate_target_url(dispatcher, IntegrationTarget::MountProbe, &target_url) {
        consecutive_429.store(0, Ordering::Release);
        return Some(AuditProbeSample {
            local_path,
            target_url: sanitized_url,
            status: None,
            category: AuditProbeCategory::TimeoutOrNetworkError,
            error: Some(format!("SSRF 校验拒绝: {}", err)),
        });
    }

    let send_res = tokio::select! {
        biased;
        _ = cancel.cancelled() => return None,
        res = client.head(&target_url).send() => res,
    };
    match send_res {
        Ok(resp) => {
            let status_code = resp.status().as_u16();
            if status_code == reqwest::StatusCode::TOO_MANY_REQUESTS.as_u16() {
                let streak = consecutive_429.fetch_add(1, Ordering::AcqRel) + 1;
                if streak >= AUDIT_CONSECUTIVE_429_ABORT {
                    aborted.store(true, Ordering::Release);
                }
            } else {
                consecutive_429.store(0, Ordering::Release);
            }

            let category = if (200..400).contains(&status_code) {
                AuditProbeCategory::Ok2xx3xx
            } else {
                AuditProbeCategory::Broken4xx5xx
            };
            let error = if category == AuditProbeCategory::Broken4xx5xx {
                Some(format!("HTTP {}", status_code))
            } else {
                None
            };
            Some(AuditProbeSample {
                local_path,
                target_url: sanitized_url,
                status: Some(status_code),
                category,
                error,
            })
        }
        Err(err) => {
            consecutive_429.store(0, Ordering::Release);
            let reason = if err.is_timeout() {
                "请求超时".to_string()
            } else {
                format!("网络错误: {}", err.without_url())
            };
            Some(AuditProbeSample {
                local_path,
                target_url: sanitized_url,
                status: None,
                category: AuditProbeCategory::TimeoutOrNetworkError,
                error: Some(reason),
            })
        }
    }
}

pub(super) async fn run_302_probes(
    dispatcher: &IntegrationDispatcher,
    candidates: Vec<(String, String)>,
    sample_limit: usize,
    timeout_ms: u64,
) -> Result<(AuditProbeSummary, Vec<AuditProbeSample>)> {
    let effective_limit = sample_limit.min(AUDIT_MAX_SAMPLE_LIMIT);
    let effective_timeout_ms = timeout_ms.clamp(AUDIT_MIN_TIMEOUT_MS, AUDIT_MAX_TIMEOUT_MS);
    let client = build_probe_client(dispatcher, Duration::from_millis(effective_timeout_ms))?;

    let consecutive_429 = Arc::new(AtomicUsize::new(0));
    let aborted = Arc::new(AtomicBool::new(false));

    let results: Vec<Option<AuditProbeSample>> =
        stream::iter(candidates.into_iter().take(effective_limit))
            .map(|(local_path, target_url)| {
                let client = client.clone();
                let consecutive_429 = Arc::clone(&consecutive_429);
                let aborted = Arc::clone(&aborted);
                async move {
                    probe_single_target(
                        dispatcher,
                        &client,
                        local_path,
                        target_url,
                        &consecutive_429,
                        &aborted,
                    )
                    .await
                }
            })
            .buffer_unordered(AUDIT_MAX_CONCURRENCY)
            .collect()
            .await;

    let mut summary = AuditProbeSummary {
        enabled: true,
        sample_limit: effective_limit,
        timeout_ms: effective_timeout_ms,
        aborted_due_to_429: aborted.load(Ordering::Acquire),
        ..Default::default()
    };
    let mut dead_302_samples = Vec::new();

    for sample in results.into_iter().flatten() {
        summary.sampled_count += 1;
        match sample.category {
            AuditProbeCategory::Ok2xx3xx => summary.ok_2xx_3xx += 1,
            AuditProbeCategory::Broken4xx5xx => {
                summary.broken_4xx_5xx += 1;
                dead_302_samples.push(sample);
            }
            AuditProbeCategory::TimeoutOrNetworkError => {
                summary.timeout_or_network_error += 1;
                dead_302_samples.push(sample);
            }
        }
    }

    Ok((summary, dead_302_samples))
}
