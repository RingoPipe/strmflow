use anyhow::{bail, Result};
use std::time::Duration;

use super::super::cache::get_poster_fetch_lock;
use super::response::{
    read_validated_image_response, validate_final_response_url, ImageResponseSpec,
    DEFAULT_IMAGE_BODY_READ_TIMEOUT,
};
use crate::integrations::http::{
    drain_and_discard, send_measured_deferred, validate_target_url, CancelSignal,
    IntegrationTarget, MAX_DRAIN_BYTES,
};
use crate::integrations::IntegrationDispatcher;

pub(in crate::integrations) async fn fetch_cached_image_url_unlocked(
    dispatcher: &IntegrationDispatcher,
    client: &reqwest::Client,
    target: IntegrationTarget,
    cache_key: &str,
    url: &str,
) -> Result<(Vec<u8>, &'static str)> {
    validate_target_url(dispatcher, target, url).inspect_err(|e| {
        tracing::warn!(
            target = target.as_str(),
            error = %e,
            "Remote image request blocked by outbound policy"
        );
    })?;
    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);
    if cancel.is_cancelled() {
        bail!("远端图片拉取已取消");
    }
    let req = client.get(url).timeout(Duration::from_secs(10));
    let (resp, mut pending_metric) = tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("远端图片拉取已取消"),
        res = send_measured_deferred(target, req) => res.map_err(|e| {
            let sanitized = e.without_url();
            tracing::warn!(
                target = target.as_str(),
                error = %sanitized,
                "Remote image request failed"
            );
            anyhow::anyhow!("远端图片请求失败: {}", sanitized)
        })?,
    };
    validate_final_response_url(dispatcher, &resp, target, &mut pending_metric)?;
    if !resp.status().is_success() {
        let status = resp.status();
        tracing::warn!(
            target = target.as_str(),
            status = status.as_u16(),
            "Remote image request returned non-success status"
        );
        drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        bail!("远端图片 HTTP {}", status);
    }

    let (bytes, ctype) = read_validated_image_response(
        resp,
        pending_metric,
        ImageResponseSpec {
            multi_ctype_err: "远端图片返回多个 Content-Type 响应头",
            reject_avif: true,
            content_len_err: |len| format!("远端图片过大 ({} bytes)", len),
            initial_cap_max: 128 * 1024,
            body_limit_err: "远端图片超过大小限制",
            empty_err: "远端图片为空".to_string(),
            warn_target: Some(target),
            body_read_timeout: DEFAULT_IMAGE_BODY_READ_TIMEOUT,
        },
        &mut cancel,
    )
    .await?;

    dispatcher
        .poster_cache
        .lock()
        .insert(cache_key.to_string(), bytes.clone(), ctype);
    Ok((bytes, ctype))
}

pub(in crate::integrations) async fn fetch_cached_image_url(
    dispatcher: &IntegrationDispatcher,
    client: &reqwest::Client,
    target: IntegrationTarget,
    cache_key: &str,
    url: &str,
) -> Result<(Vec<u8>, &'static str)> {
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(cache_key) {
        return Ok(hit);
    }
    validate_target_url(dispatcher, target, url).inspect_err(|e| {
        tracing::warn!(
            target = target.as_str(),
            error = %e,
            "Remote image request blocked by outbound policy"
        );
    })?;
    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);
    if cancel.is_cancelled() {
        bail!("远端图片拉取已取消");
    }
    let key_lock = get_poster_fetch_lock(dispatcher, cache_key);
    let _flight_guard = tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("远端图片拉取已取消"),
        guard = key_lock.lock() => guard,
    };
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(cache_key) {
        return Ok(hit);
    }
    let _permit = tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("远端图片拉取已取消"),
        permit = dispatcher.remote_cover_semaphore.acquire() => {
            permit.map_err(|_| anyhow::anyhow!("远端封面并发控制已关闭"))?
        }
    };
    fetch_cached_image_url_unlocked(dispatcher, client, target, cache_key, url).await
}
