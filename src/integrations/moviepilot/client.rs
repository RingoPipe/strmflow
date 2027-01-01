use super::super::http::{
    drain_and_discard, outcome_for_body_error, read_bounded_json, read_bounded_text,
    send_measured_with_retry, validate_target_url, CancelSignal, IntegrationOutcome,
    IntegrationTarget, ResiliencePolicy, RetrySendError, MAX_DRAIN_BYTES,
};
use super::super::IntegrationDispatcher;
use super::parse::extract_env_string;
use crate::models::MoviePilotConfig;
use anyhow::{anyhow, bail, Result};
use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

pub(super) const MOVIEPILOT_MAX_RESPONSE_BYTES: usize = 512 * 1024;

pub(super) fn redact_api_key(raw: &str, api_key: &str) -> String {
    if api_key.len() < 4 {
        return raw.to_string();
    }
    let mut redacted = raw.replace(api_key, "[REDACTED]");
    let encoded: String = url::form_urlencoded::byte_serialize(api_key.as_bytes()).collect();
    if !encoded.is_empty() && encoded != api_key {
        redacted = redacted.replace(&encoded, "[REDACTED]");
    }
    redacted
}

#[derive(Debug, Clone, Serialize)]
pub struct MoviePilotTestResult {
    pub connected: bool,
    pub movie_rename_format: String,
    pub tv_rename_format: String,
    pub message: String,
}

pub(super) fn normalized_base_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("请先填写 MoviePilot / NEO 服务地址");
    }
    if trimmed.chars().any(|c| c.is_control()) {
        bail!("MoviePilot 服务地址包含非法控制字符");
    }
    let mut parsed = url::Url::parse(trimmed)
        .map_err(|_| anyhow!("MoviePilot 服务地址必须为有效的 http:// 或 https:// URL"))?;
    match parsed.scheme() {
        "http" | "https" => {}
        _ => bail!("MoviePilot 服务地址必须以 http:// 或 https:// 开头"),
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        bail!("MoviePilot 服务地址不允许包含内嵌凭据");
    }
    if parsed.host_str().is_none_or(|h| h.trim().is_empty()) {
        bail!("MoviePilot 服务地址缺少有效主机名");
    }
    parsed.set_query(None);
    parsed.set_fragment(None);
    Ok(parsed.as_str().trim_end_matches('/').to_string())
}

pub(in crate::integrations) async fn fetch_rename_formats(
    dispatcher: &IntegrationDispatcher,
    cfg: &MoviePilotConfig,
) -> Result<MoviePilotTestResult> {
    let base = normalized_base_url(&cfg.host)?;
    let url = format!("{}/api/v1/system/env", base);
    validate_target_url(dispatcher, IntegrationTarget::MoviePilot, &url).inspect_err(|e| {
        tracing::warn!(
            error = %e,
            "MoviePilot rename formats request blocked by outbound policy"
        );
    })?;

    let timeout = Duration::from_secs(cfg.timeout_seconds.clamp(3, 15));
    let api_key = cfg.api_key.trim();
    if api_key.chars().any(|c| c.is_control()) {
        bail!("MoviePilot API Key 包含非法控制字符");
    }
    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);

    let (resp, mut pending_metric) = send_measured_with_retry(
        dispatcher,
        IntegrationTarget::MoviePilot,
        &base,
        ResiliencePolicy::moviepilot_retry(),
        &mut cancel,
        || {
            let mut req = dispatcher
                .lan_client
                .get(&url)
                .header("Accept", "application/json")
                .timeout(timeout);
            if !api_key.is_empty() {
                req = req.header("X-API-KEY", api_key);
            }
            req
        },
    )
    .await
    .map_err(|e| match e {
        RetrySendError::Transport(err) => {
            let sanitized = redact_api_key(&err.without_url().to_string(), api_key);
            tracing::warn!(
                error = %sanitized,
                "MoviePilot rename formats request failed"
            );
            anyhow!("连接 MoviePilot 失败：{}", sanitized)
        }
        RetrySendError::CircuitOpen { retry_after } => {
            let secs = retry_after.as_secs().max(1);
            tracing::warn!(
                retry_after_secs = secs,
                "MoviePilot rename formats request fast-failed by circuit breaker"
            );
            anyhow!("MoviePilot 熔断保护中，请 {} 秒后重试", secs)
        }
        RetrySendError::Cancelled => anyhow!("MoviePilot 请求已取消"),
    })?;
    if let Err(err) = dispatcher.validate_outbound_url(resp.url().as_str()) {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::PolicyBlocked);
        }
        tracing::warn!(
            error = %err,
            "MoviePilot rename formats final URL blocked by outbound policy after redirect"
        );
        return Err(err);
    }
    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!("MoviePilot 请求已取消"),
            _ = drain_and_discard(resp, MAX_DRAIN_BYTES) => {}
        }
        tracing::warn!(
            status = status.as_u16(),
            "MoviePilot rename formats authentication failed"
        );
        bail!(
            "MoviePilot 鉴权失败 (HTTP {})，请检查 API Key (API_TOKEN)",
            status.as_u16()
        );
    }
    if !status.is_success() {
        let body = tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!("MoviePilot 请求已取消"),
            res = read_bounded_text(resp, MAX_DRAIN_BYTES) => res.unwrap_or_default(),
        };
        let safe_body = redact_api_key(&body, api_key);
        tracing::warn!(
            status = status.as_u16(),
            body_snippet = %crate::outbound::truncate_body_for_log(&safe_body, 256),
            "MoviePilot rename formats returned non-success status"
        );
        bail!("MoviePilot 返回异常状态 HTTP {}", status.as_u16());
    }

    let json_res = tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("MoviePilot 请求已取消"),
        res = read_bounded_json::<Value>(resp, MOVIEPILOT_MAX_RESPONSE_BYTES) => res,
    };
    let json: Value = match json_res {
        Ok(val) => val,
        Err(e) => {
            if let Some(m) = pending_metric.take() {
                m.record(outcome_for_body_error(&e));
            }
            let safe_err = redact_api_key(&e.to_string(), api_key);
            tracing::warn!(
                status = status.as_u16(),
                error = %safe_err,
                "MoviePilot rename formats response read or parse failed"
            );
            return Err(anyhow!("解析 MoviePilot 响应失败：{}", safe_err));
        }
    };
    if json.get("success").and_then(|v| v.as_bool()) == Some(false) {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        let msg = json
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("接口返回失败");
        let safe_msg = crate::outbound::truncate_body_for_log(&redact_api_key(msg, api_key), 256);
        tracing::warn!(
            status = status.as_u16(),
            reason = %safe_msg,
            "MoviePilot rename formats API returned success=false"
        );
        bail!("MoviePilot 接口拒绝：{}", safe_msg);
    }
    if let Some(m) = pending_metric.take() {
        m.record(IntegrationOutcome::Success);
    }

    let movie_fmt = extract_env_string(&json, "MOVIE_RENAME_FORMAT");
    let tv_fmt = extract_env_string(&json, "TV_RENAME_FORMAT");
    let mut count = 0;
    if !movie_fmt.is_empty() {
        count += 1;
    }
    if !tv_fmt.is_empty() {
        count += 1;
    }
    let message = if count > 0 {
        format!("连接成功，已读取 {} 套重命名模板", count)
    } else {
        "连接成功（未在 /api/v1/system/env 中检测到自定义重命名模板）".to_string()
    };

    Ok(MoviePilotTestResult {
        connected: true,
        movie_rename_format: movie_fmt,
        tv_rename_format: tv_fmt,
        message,
    })
}
