use crate::models::EmbyServerConfig;
use anyhow::{bail, Result};
use std::time::Duration;

use super::super::emby::EmbyClient;
use super::super::http::{
    classify_reqwest_error, drain_and_discard, normalize_base_url, send_measured_deferred,
    validate_target_url, IntegrationOutcome, IntegrationTarget, MAX_DRAIN_BYTES,
};
use super::super::IntegrationDispatcher;
use super::cache::get_poster_fetch_lock;
use super::formatting::{is_valid_poster_tag, validate_poster_content_type};

pub const MAX_EMBY_POSTER_BYTES: usize = 5 * 1024 * 1024;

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
    if item_id.is_empty()
        || !item_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("非法 Emby ItemId");
    }
    let clean_variant = match variant {
        "Backdrop/0" | "Thumb" | "Primary" => variant,
        other => bail!("不支持的 Emby 图片类型: {}", other),
    };
    let base_host = normalize_base_url(&srv.host);
    let target_url = format!(
        "{}/emby/Items/{}/Images/{}",
        base_host, item_id, clean_variant
    );
    dispatcher.validate_outbound_url(&target_url)?;

    let cache_key = format!(
        "emby_img|{}|{}|{}|{}|{}|{}",
        srv.id, base_host, item_id, clean_variant, max_width, quality
    );
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(&cache_key) {
        return Ok(hit);
    }

    let key_lock = get_poster_fetch_lock(dispatcher, &cache_key);
    let _flight_guard = key_lock.lock().await;
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(&cache_key) {
        return Ok(hit);
    }

    let _permit = dispatcher
        .remote_cover_semaphore
        .acquire()
        .await
        .map_err(|_| anyhow::anyhow!("远端封面并发控制已关闭"))?;

    let client = EmbyClient::from_server(dispatcher, srv);
    let path = format!("/emby/Items/{}/Images/{}", item_id, clean_variant);
    let max_w_str = max_width.to_string();
    let qual_str = quality.to_string();
    let query = vec![
        ("maxWidth", max_w_str.as_str()),
        ("quality", qual_str.as_str()),
    ];
    let (mut resp, mut pending_metric) = client
        .get(&path, &query, Some(Duration::from_secs(10)))
        .await?;
    if !resp.status().is_success() {
        let status = resp.status();
        drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        bail!("Emby {} 拉取失败 HTTP {}", clean_variant, status);
    }
    let mut ctype_headers = resp.headers().get_all(reqwest::header::CONTENT_TYPE).iter();
    let first_ctype = ctype_headers.next();
    if ctype_headers.next().is_some() {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        bail!("Emby 图片返回多个 Content-Type 响应头");
    }
    let ctype = match validate_poster_content_type(first_ctype.and_then(|v| v.to_str().ok())) {
        Ok(ct) => ct,
        Err(e) => {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::AppError);
            }
            return Err(e);
        }
    };
    if let Some(content_len) = resp.content_length() {
        if content_len > MAX_EMBY_POSTER_BYTES as u64 {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::AppError);
            }
            bail!("Emby 图片响应体过大 ({} bytes)", content_len);
        }
    }
    let initial_cap = resp
        .content_length()
        .map(|len| (len as usize).min(128 * 1024))
        .unwrap_or(0);
    let mut bytes = Vec::with_capacity(initial_cap);
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if bytes.len().saturating_add(chunk.len()) > MAX_EMBY_POSTER_BYTES {
                    if let Some(m) = pending_metric.take() {
                        m.record(IntegrationOutcome::AppError);
                    }
                    bail!("Emby 图片响应体超过大小限制");
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(e) => {
                if let Some(m) = pending_metric.take() {
                    m.record(classify_reqwest_error(&e));
                }
                return Err(e.without_url().into());
            }
        }
    }
    if bytes.is_empty() {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        bail!("Emby {} 返回空图片", clean_variant);
    }
    if let Some(m) = pending_metric.take() {
        m.record(IntegrationOutcome::Success);
    }
    dispatcher
        .poster_cache
        .lock()
        .insert(cache_key, bytes.clone(), ctype);
    Ok((bytes, ctype))
}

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
    let req = client.get(url).timeout(Duration::from_secs(10));
    let (mut resp, mut pending_metric) =
        send_measured_deferred(target, req).await.map_err(|e| {
            let sanitized = e.without_url();
            tracing::warn!(
                target = target.as_str(),
                error = %sanitized,
                "Remote image request failed"
            );
            anyhow::anyhow!("远端图片请求失败: {}", sanitized)
        })?;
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
    let mut ctype_headers = resp.headers().get_all(reqwest::header::CONTENT_TYPE).iter();
    let first_ctype = ctype_headers.next();
    if ctype_headers.next().is_some() {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        tracing::warn!(
            target = target.as_str(),
            "Remote image response contained multiple Content-Type headers"
        );
        bail!("远端图片返回多个 Content-Type 响应头");
    }
    let ctype = match validate_poster_content_type(first_ctype.and_then(|v| v.to_str().ok())) {
        Ok(ct) => ct,
        Err(e) => {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::AppError);
            }
            tracing::warn!(
                target = target.as_str(),
                error = %e,
                "Remote image response had invalid Content-Type"
            );
            return Err(e);
        }
    };
    if ctype == "image/avif" {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        tracing::warn!(
            target = target.as_str(),
            content_type = ctype,
            "Remote image format is not supported for notification cover"
        );
        bail!("远端图片格式 image/avif 不适用于通知封面");
    }
    if let Some(content_len) = resp.content_length() {
        if content_len > MAX_EMBY_POSTER_BYTES as u64 {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::AppError);
            }
            tracing::warn!(
                target = target.as_str(),
                content_length = content_len,
                "Remote image exceeded Content-Length size limit"
            );
            bail!("远端图片过大 ({} bytes)", content_len);
        }
    }
    let mut bytes = Vec::with_capacity(
        resp.content_length()
            .map(|l| (l as usize).min(128 * 1024))
            .unwrap_or(0),
    );
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if bytes.len().saturating_add(chunk.len()) > MAX_EMBY_POSTER_BYTES {
                    if let Some(m) = pending_metric.take() {
                        m.record(IntegrationOutcome::AppError);
                    }
                    tracing::warn!(
                        target = target.as_str(),
                        "Remote image body exceeded maximum byte limit"
                    );
                    bail!("远端图片超过大小限制");
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(e) => {
                if let Some(m) = pending_metric.take() {
                    m.record(classify_reqwest_error(&e));
                }
                let sanitized = e.without_url();
                tracing::warn!(
                    target = target.as_str(),
                    error = %sanitized,
                    "Remote image body read failed"
                );
                return Err(sanitized.into());
            }
        }
    }
    if bytes.is_empty() {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        tracing::warn!(
            target = target.as_str(),
            "Remote image response body was empty"
        );
        bail!("远端图片为空");
    }
    if let Some(m) = pending_metric.take() {
        m.record(IntegrationOutcome::Success);
    }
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
    let key_lock = get_poster_fetch_lock(dispatcher, cache_key);
    let _flight_guard = key_lock.lock().await;
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(cache_key) {
        return Ok(hit);
    }
    let _permit = dispatcher
        .remote_cover_semaphore
        .acquire()
        .await
        .map_err(|_| anyhow::anyhow!("远端封面并发控制已关闭"))?;
    fetch_cached_image_url_unlocked(dispatcher, client, target, cache_key, url).await
}

async fn proxy_emby_poster_with_options(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
    item_id: &str,
    tag: Option<&str>,
    prefer_webp: bool,
) -> Result<(Vec<u8>, &'static str)> {
    if item_id.is_empty()
        || !item_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("非法 Emby ItemId");
    }
    let base_host = normalize_base_url(&srv.host);
    let target_url = format!("{}/emby/Items/{}/Images/Primary", base_host, item_id);
    dispatcher.validate_outbound_url(&target_url)?;

    let clean_tag = tag.map(str::trim).filter(|t| is_valid_poster_tag(t));
    let cache_key = format!(
        "{}|{}|{}|{}|{}",
        srv.id,
        base_host,
        item_id,
        clean_tag.unwrap_or(""),
        if prefer_webp { "webp240" } else { "raw340" }
    );
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(&cache_key) {
        return Ok(hit);
    }

    let key_lock = get_poster_fetch_lock(dispatcher, &cache_key);
    let _flight_guard = key_lock.lock().await;
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(&cache_key) {
        return Ok(hit);
    }

    let _permit = dispatcher
        .remote_cover_semaphore
        .acquire()
        .await
        .map_err(|_| anyhow::anyhow!("远端封面并发控制已关闭"))?;

    let client = EmbyClient::from_server(dispatcher, srv);
    let path = format!("/emby/Items/{}/Images/Primary", item_id);
    let mut query: Vec<(&str, &str)> = if prefer_webp {
        vec![("maxWidth", "240"), ("quality", "80"), ("format", "webp")]
    } else {
        vec![("maxWidth", "340"), ("quality", "85")]
    };
    if let Some(t) = clean_tag {
        query.push(("tag", t));
    }
    let (mut resp, mut pending_metric) = client
        .get(&path, &query, Some(Duration::from_secs(10)))
        .await?;
    if !resp.status().is_success() {
        let status = resp.status();
        drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        bail!("Emby 海报拉取失败 HTTP {}", status);
    }

    let mut ctype_headers = resp.headers().get_all(reqwest::header::CONTENT_TYPE).iter();
    let first_ctype = ctype_headers.next();
    if ctype_headers.next().is_some() {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        bail!("Emby 海报返回多个 Content-Type 响应头");
    }
    let ctype = match validate_poster_content_type(first_ctype.and_then(|v| v.to_str().ok())) {
        Ok(ct) => ct,
        Err(e) => {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::AppError);
            }
            return Err(e);
        }
    };

    if let Some(content_len) = resp.content_length() {
        if content_len > MAX_EMBY_POSTER_BYTES as u64 {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::AppError);
            }
            bail!(
                "Emby 海报响应体过大 ({} bytes > {} bytes)",
                content_len,
                MAX_EMBY_POSTER_BYTES
            );
        }
    }

    let initial_cap = resp
        .content_length()
        .map(|len| (len as usize).min(64 * 1024))
        .unwrap_or(0);
    let mut bytes = Vec::with_capacity(initial_cap);
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if bytes.len().saturating_add(chunk.len()) > MAX_EMBY_POSTER_BYTES {
                    if let Some(m) = pending_metric.take() {
                        m.record(IntegrationOutcome::AppError);
                    }
                    bail!(
                        "Emby 海报响应体超过大小限制 ({} bytes)",
                        MAX_EMBY_POSTER_BYTES
                    );
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(e) => {
                if let Some(m) = pending_metric.take() {
                    m.record(classify_reqwest_error(&e));
                }
                return Err(e.without_url().into());
            }
        }
    }
    if bytes.is_empty() {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        bail!("Emby 海报返回空图片");
    }
    if let Some(m) = pending_metric.take() {
        m.record(IntegrationOutcome::Success);
    }
    dispatcher
        .poster_cache
        .lock()
        .insert(cache_key, bytes.clone(), ctype);
    Ok((bytes, ctype))
}
