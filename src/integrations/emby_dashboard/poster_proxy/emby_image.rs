use crate::models::EmbyServerConfig;
use anyhow::{anyhow, bail, Result};
use std::time::Duration;

use super::super::cache::get_poster_fetch_lock;
use super::super::formatting::is_valid_poster_tag;
use super::response::{
    read_validated_image_response, redact_secret, validate_emby_item_id,
    validate_final_response_url, ImageResponseSpec, DEFAULT_IMAGE_BODY_READ_TIMEOUT,
};
use super::MAX_EMBY_POSTER_BYTES;
use crate::integrations::emby::EmbyClient;
use crate::integrations::http::{
    drain_and_discard, normalize_base_url, CancelSignal, IntegrationTarget, MAX_DRAIN_BYTES,
};
use crate::integrations::IntegrationDispatcher;

pub(in crate::integrations) async fn proxy_emby_poster(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
    item_id: &str,
) -> Result<(Vec<u8>, &'static str)> {
    proxy_emby_poster_with_options(dispatcher, srv, item_id, None, false).await
}

pub(in crate::integrations) async fn proxy_emby_poster_cached(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
    item_id: &str,
    tag: Option<&str>,
    prefer_webp: bool,
) -> Result<(Vec<u8>, &'static str)> {
    proxy_emby_poster_with_options(dispatcher, srv, item_id, tag, prefer_webp).await
}

pub(in crate::integrations) async fn proxy_emby_image_variant(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
    item_id: &str,
    variant: &str,
    max_width: u32,
    quality: u32,
) -> Result<(Vec<u8>, &'static str)> {
    validate_emby_item_id(item_id)?;
    let clean_variant = match variant {
        "Backdrop/0" | "Thumb" | "Primary" => variant,
        other => {
            let safe_other: String = other
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            bail!(
                "不支持的 Emby 图片类型: {}",
                crate::outbound::truncate_body_for_log(&safe_other, 64)
            );
        }
    };
    let clamped_width = max_width.clamp(1, 4096);
    let clamped_quality = quality.clamp(1, 100);
    let base_host = normalize_base_url(&srv.host);
    let client = EmbyClient::from_server(dispatcher, srv);
    let path = format!("/emby/Items/{}/Images/{}", item_id, clean_variant);
    client
        .validated_url(&path)
        .map_err(|e| anyhow!("{}", redact_secret(&e.to_string(), &srv.api_key)))?;

    let cache_key = format!(
        "emby_img|{}|{:?}|{}|{}|{}|{}|{}",
        srv.id, srv.server_type, base_host, item_id, clean_variant, clamped_width, clamped_quality
    );
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(&cache_key) {
        return Ok(hit);
    }

    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);
    if cancel.is_cancelled() {
        bail!("Emby 图片拉取已取消");
    }

    let key_lock = get_poster_fetch_lock(dispatcher, &cache_key);
    let _flight_guard = tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("Emby 图片拉取已取消"),
        guard = key_lock.lock() => guard,
    };
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(&cache_key) {
        return Ok(hit);
    }

    let _permit = tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("Emby 图片拉取已取消"),
        permit = dispatcher.remote_cover_semaphore.acquire() => {
            permit.map_err(|_| anyhow!("远端封面并发控制已关闭"))?
        }
    };

    let max_w_str = clamped_width.to_string();
    let qual_str = clamped_quality.to_string();
    let query = vec![
        ("maxWidth", max_w_str.as_str()),
        ("quality", qual_str.as_str()),
    ];
    let (resp, mut pending_metric) = tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("Emby 图片拉取已取消"),
        res = client.get(&path, &query, Some(Duration::from_secs(10))) => {
            res.map_err(|e| anyhow!("{}", redact_secret(&e.to_string(), &srv.api_key)))?
        }
    };
    validate_final_response_url(
        dispatcher,
        &resp,
        IntegrationTarget::Emby,
        &mut pending_metric,
    )
    .map_err(|e| anyhow!("{}", redact_secret(&e.to_string(), &srv.api_key)))?;
    if !resp.status().is_success() {
        let status = resp.status();
        drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        bail!("Emby {} 拉取失败 HTTP {}", clean_variant, status);
    }

    let (bytes, ctype) = read_validated_image_response(
        resp,
        pending_metric,
        ImageResponseSpec {
            multi_ctype_err: "Emby 图片返回多个 Content-Type 响应头",
            reject_avif: false,
            content_len_err: |len| format!("Emby 图片响应体过大 ({} bytes)", len),
            initial_cap_max: 128 * 1024,
            body_limit_err: "Emby 图片响应体超过大小限制",
            empty_err: format!("Emby {} 返回空图片", clean_variant),
            warn_target: None,
            body_read_timeout: DEFAULT_IMAGE_BODY_READ_TIMEOUT,
        },
        &mut cancel,
    )
    .await
    .map_err(|e| anyhow!("{}", redact_secret(&e.to_string(), &srv.api_key)))?;

    dispatcher
        .poster_cache
        .lock()
        .insert(cache_key, bytes.clone(), ctype);
    Ok((bytes, ctype))
}

async fn proxy_emby_poster_with_options(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
    item_id: &str,
    tag: Option<&str>,
    prefer_webp: bool,
) -> Result<(Vec<u8>, &'static str)> {
    validate_emby_item_id(item_id)?;
    let base_host = normalize_base_url(&srv.host);
    let client = EmbyClient::from_server(dispatcher, srv);
    let path = format!("/emby/Items/{}/Images/Primary", item_id);
    client
        .validated_url(&path)
        .map_err(|e| anyhow!("{}", redact_secret(&e.to_string(), &srv.api_key)))?;

    let clean_tag = tag.map(str::trim).filter(|t| is_valid_poster_tag(t));
    let cache_key = format!(
        "{}|{:?}|{}|{}|{}|{}",
        srv.id,
        srv.server_type,
        base_host,
        item_id,
        clean_tag.unwrap_or(""),
        if prefer_webp { "webp240" } else { "raw340" }
    );
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(&cache_key) {
        return Ok(hit);
    }

    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);
    if cancel.is_cancelled() {
        bail!("Emby 海报拉取已取消");
    }

    let key_lock = get_poster_fetch_lock(dispatcher, &cache_key);
    let _flight_guard = tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("Emby 海报拉取已取消"),
        guard = key_lock.lock() => guard,
    };
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(&cache_key) {
        return Ok(hit);
    }

    let _permit = tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("Emby 海报拉取已取消"),
        permit = dispatcher.remote_cover_semaphore.acquire() => {
            permit.map_err(|_| anyhow!("远端封面并发控制已关闭"))?
        }
    };

    let mut query: Vec<(&str, &str)> = if prefer_webp {
        vec![("maxWidth", "240"), ("quality", "80"), ("format", "webp")]
    } else {
        vec![("maxWidth", "340"), ("quality", "85")]
    };
    if let Some(t) = clean_tag {
        query.push(("tag", t));
    }
    let (resp, mut pending_metric) = tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("Emby 海报拉取已取消"),
        res = client.get(&path, &query, Some(Duration::from_secs(10))) => {
            res.map_err(|e| anyhow!("{}", redact_secret(&e.to_string(), &srv.api_key)))?
        }
    };
    validate_final_response_url(
        dispatcher,
        &resp,
        IntegrationTarget::Emby,
        &mut pending_metric,
    )
    .map_err(|e| anyhow!("{}", redact_secret(&e.to_string(), &srv.api_key)))?;
    if !resp.status().is_success() {
        let status = resp.status();
        drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        bail!("Emby 海报拉取失败 HTTP {}", status);
    }

    let body_limit_err = format!(
        "Emby 海报响应体超过大小限制 ({} bytes)",
        MAX_EMBY_POSTER_BYTES
    );
    let (bytes, ctype) = read_validated_image_response(
        resp,
        pending_metric,
        ImageResponseSpec {
            multi_ctype_err: "Emby 海报返回多个 Content-Type 响应头",
            reject_avif: false,
            content_len_err: |len| {
                format!(
                    "Emby 海报响应体过大 ({} bytes > {} bytes)",
                    len, MAX_EMBY_POSTER_BYTES
                )
            },
            initial_cap_max: 64 * 1024,
            body_limit_err: &body_limit_err,
            empty_err: "Emby 海报返回空图片".to_string(),
            warn_target: None,
            body_read_timeout: DEFAULT_IMAGE_BODY_READ_TIMEOUT,
        },
        &mut cancel,
    )
    .await
    .map_err(|e| anyhow!("{}", redact_secret(&e.to_string(), &srv.api_key)))?;

    dispatcher
        .poster_cache
        .lock()
        .insert(cache_key, bytes.clone(), ctype);
    Ok((bytes, ctype))
}
