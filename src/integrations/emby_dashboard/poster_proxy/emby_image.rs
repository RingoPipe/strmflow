use crate::models::EmbyServerConfig;
use anyhow::{bail, Result};
use std::time::Duration;

use super::super::cache::get_poster_fetch_lock;
use super::super::formatting::is_valid_poster_tag;
use super::response::{read_validated_image_response, validate_emby_item_id, ImageResponseSpec};
use super::MAX_EMBY_POSTER_BYTES;
use crate::integrations::emby::EmbyClient;
use crate::integrations::http::{drain_and_discard, normalize_base_url, MAX_DRAIN_BYTES};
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
    let (resp, pending_metric) = client
        .get(&path, &query, Some(Duration::from_secs(10)))
        .await?;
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
        },
    )
    .await?;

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
    let (resp, pending_metric) = client
        .get(&path, &query, Some(Duration::from_secs(10)))
        .await?;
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
        },
    )
    .await?;

    dispatcher
        .poster_cache
        .lock()
        .insert(cache_key, bytes.clone(), ctype);
    Ok((bytes, ctype))
}
