use anyhow::{anyhow, bail, Result};
use std::time::Duration;

use super::super::formatting::validate_poster_content_type;
use super::MAX_EMBY_POSTER_BYTES;
use crate::integrations::http::{
    classify_reqwest_error, CancelSignal, IntegrationOutcome, IntegrationTarget, PendingMeasurement,
};
use crate::integrations::IntegrationDispatcher;

pub(super) const DEFAULT_IMAGE_BODY_READ_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) struct ImageResponseSpec<'a> {
    pub(super) multi_ctype_err: &'a str,
    pub(super) reject_avif: bool,
    pub(super) content_len_err: fn(u64) -> String,
    pub(super) initial_cap_max: usize,
    pub(super) body_limit_err: &'a str,
    pub(super) empty_err: String,
    pub(super) warn_target: Option<IntegrationTarget>,
    pub(super) body_read_timeout: Duration,
}

pub(super) fn redact_secret(raw: &str, secret: &str) -> String {
    let trimmed = secret.trim();
    if trimmed.len() < 4 {
        return raw.to_string();
    }
    let mut redacted = raw.replace(trimmed, "[REDACTED]");
    let encoded: String = url::form_urlencoded::byte_serialize(trimmed.as_bytes()).collect();
    if !encoded.is_empty() && encoded != trimmed {
        redacted = redacted.replace(&encoded, "[REDACTED]");
    }
    redacted
}

pub(super) fn validate_final_response_url(
    dispatcher: &IntegrationDispatcher,
    resp: &reqwest::Response,
    target: IntegrationTarget,
    pending_metric: &mut Option<PendingMeasurement>,
) -> Result<()> {
    let final_url = resp.url().as_str();
    if let Err(err) = dispatcher.validate_outbound_url(final_url) {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::PolicyBlocked);
        }
        tracing::warn!(
            target = target.as_str(),
            error = %err,
            "Image response final URL blocked by outbound policy after redirect"
        );
        return Err(err);
    }
    Ok(())
}

pub(super) fn validate_emby_item_id(item_id: &str) -> Result<()> {
    if item_id.is_empty()
        || item_id.len() > 128
        || !item_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("非法 Emby ItemId");
    }
    Ok(())
}

pub(super) async fn read_validated_image_response(
    mut resp: reqwest::Response,
    mut pending_metric: Option<PendingMeasurement>,
    spec: ImageResponseSpec<'_>,
    cancel: &mut CancelSignal<'_>,
) -> Result<(Vec<u8>, &'static str)> {
    let mut ctype_headers = resp.headers().get_all(reqwest::header::CONTENT_TYPE).iter();
    let first_ctype = ctype_headers.next();
    if ctype_headers.next().is_some() {
        record_app_error(&mut pending_metric);
        if let Some(target) = spec.warn_target {
            tracing::warn!(
                target = target.as_str(),
                "Remote image response contained multiple Content-Type headers"
            );
        }
        bail!("{}", spec.multi_ctype_err);
    }

    let ctype = match validate_poster_content_type(first_ctype.and_then(|v| v.to_str().ok())) {
        Ok(ct) => ct,
        Err(e) => {
            record_app_error(&mut pending_metric);
            if let Some(target) = spec.warn_target {
                tracing::warn!(
                    target = target.as_str(),
                    error = %e,
                    "Remote image response had invalid Content-Type"
                );
            }
            return Err(e);
        }
    };

    if spec.reject_avif && ctype == "image/avif" {
        record_app_error(&mut pending_metric);
        if let Some(target) = spec.warn_target {
            tracing::warn!(
                target = target.as_str(),
                content_type = ctype,
                "Remote image format is not supported for notification cover"
            );
        }
        bail!("远端图片格式 image/avif 不适用于通知封面");
    }

    if let Some(content_len) = resp.content_length() {
        if content_len > MAX_EMBY_POSTER_BYTES as u64 {
            record_app_error(&mut pending_metric);
            if let Some(target) = spec.warn_target {
                tracing::warn!(
                    target = target.as_str(),
                    content_length = content_len,
                    "Remote image exceeded Content-Length size limit"
                );
            }
            bail!("{}", (spec.content_len_err)(content_len));
        }
    }

    let initial_cap = resp
        .content_length()
        .map(|len| {
            usize::try_from(len)
                .unwrap_or(spec.initial_cap_max)
                .min(spec.initial_cap_max)
        })
        .unwrap_or(0);
    let mut bytes = Vec::with_capacity(initial_cap);
    let body_read = tokio::time::timeout(spec.body_read_timeout, async {
        loop {
            let next_chunk = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(anyhow!("图片拉取已取消")),
                chunk = resp.chunk() => chunk,
            };
            match next_chunk {
                Ok(Some(chunk)) => {
                    if bytes.len().saturating_add(chunk.len()) > MAX_EMBY_POSTER_BYTES {
                        record_app_error(&mut pending_metric);
                        if let Some(target) = spec.warn_target {
                            tracing::warn!(
                                target = target.as_str(),
                                "Remote image body exceeded maximum byte limit"
                            );
                        }
                        bail!("{}", spec.body_limit_err);
                    }
                    bytes.extend_from_slice(&chunk);
                }
                Ok(None) => return Ok(()),
                Err(e) => {
                    if let Some(m) = pending_metric.take() {
                        m.record(classify_reqwest_error(&e));
                    }
                    let sanitized = e.without_url();
                    if let Some(target) = spec.warn_target {
                        tracing::warn!(
                            target = target.as_str(),
                            error = %sanitized,
                            "Remote image body read failed"
                        );
                    }
                    return Err(sanitized.into());
                }
            }
        }
    })
    .await;

    match body_read {
        Ok(Ok(())) => {}
        Ok(Err(err)) => return Err(err),
        Err(_) => {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::Timeout);
            }
            if let Some(target) = spec.warn_target {
                tracing::warn!(target = target.as_str(), "Remote image body read timed out");
            }
            bail!("图片响应体读取超时");
        }
    }

    if bytes.is_empty() {
        record_app_error(&mut pending_metric);
        if let Some(target) = spec.warn_target {
            tracing::warn!(
                target = target.as_str(),
                "Remote image response body was empty"
            );
        }
        bail!("{}", spec.empty_err);
    }

    if let Some(m) = pending_metric.take() {
        m.record(IntegrationOutcome::Success);
    }
    Ok((bytes, ctype))
}

fn record_app_error(pending_metric: &mut Option<PendingMeasurement>) {
    if let Some(m) = pending_metric.take() {
        m.record(IntegrationOutcome::AppError);
    }
}
