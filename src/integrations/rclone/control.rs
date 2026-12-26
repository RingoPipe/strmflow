use super::super::http::{
    clamp_timeout_secs, classify_reqwest_error, join_url, read_bounded_text,
    send_measured_deferred, send_measured_with_retry, validate_target_url, CancelSignal,
    IntegrationOutcome, IntegrationTarget, ResiliencePolicy, RetrySendError,
    MAX_CONTROL_RESPONSE_BYTES,
};
use super::super::{DispatchReport, IntegrationDispatcher};
use super::dispatch::MAX_CONCURRENT_RCLONE_TARGETS;
use super::response::{inspect_rclone_json_body, redact_rclone_secret};
use crate::models::RcloneTarget;
use crate::outbound::truncate_body_for_log;
use anyhow::{bail, Result};
use futures::stream::{self, StreamExt};
use serde_json::json;

pub(in super::super) async fn full_refresh_rclone_targets_report(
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

pub(in super::super) async fn full_refresh_rclone_targets(
    dispatcher: &IntegrationDispatcher,
    targets: &[RcloneTarget],
) -> Vec<String> {
    full_refresh_rclone_targets_report(dispatcher, targets)
        .await
        .into_logs()
}

pub(in super::super) async fn test_or_full_refresh_rclone(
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
    let txt_res = tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("Rclone [{}] 请求已取消", target.name),
        res = read_bounded_text(resp, MAX_CONTROL_RESPONSE_BYTES) => res,
    };
    let txt = match txt_res {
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
