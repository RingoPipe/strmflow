use crate::integrations::emby_dashboard::{fetch_cached_image_url, proxy_emby_image_variant};
use crate::integrations::http::IntegrationTarget;
use crate::integrations::notifications::EmbyMediaNotifyCard;
use crate::integrations::IntegrationDispatcher;
use crate::models::EmbyServerConfig;

use super::super::cover::{
    fetch_tmdb_cover_bytes, is_safe_tmdb_image_path, read_local_cover_with_guard,
    EmbyCoverFetchOptions, DEFAULT_LOCAL_COVER_TIMEOUT,
};
use super::super::library::is_valid_emby_item_id;
use super::EnrichIds;

pub(super) struct CoverFallbackInputs<'a> {
    pub(super) mp_cover_url: &'a str,
    pub(super) uploaded_image: Option<(Vec<u8>, &'static str)>,
    pub(super) prefer_backdrop: bool,
}

pub(super) async fn resolve_card_cover(
    dispatcher: &IntegrationDispatcher,
    card: &mut EmbyMediaNotifyCard,
    ids: &EnrichIds<'_>,
    srv_opt: Option<&EmbyServerConfig>,
    http_client: Option<&reqwest::Client>,
    cover_opts: Option<&EmbyCoverFetchOptions<'_>>,
    inputs: CoverFallbackInputs<'_>,
) {
    let local_roots_owned: Vec<String> = cover_opts
        .map(|o| o.local_roots.to_vec())
        .unwrap_or_default();
    if !local_roots_owned.is_empty() && !card.item_path.trim().is_empty() {
        let sem = cover_opts.and_then(|o| o.blocking_fs_semaphore.clone());
        let timeout = cover_opts
            .and_then(|o| o.local_cover_timeout)
            .unwrap_or(DEFAULT_LOCAL_COVER_TIMEOUT);
        if let Some((bytes, ctype)) = read_local_cover_with_guard(
            card.item_path.clone(),
            local_roots_owned,
            inputs.prefer_backdrop,
            sem,
            timeout,
        )
        .await
        {
            card.poster_bytes = Some(bytes);
            card.poster_content_type = Some(ctype);
        }
    }

    if card.poster_bytes.is_none() {
        if let (Some(opts), Some(cli)) = (cover_opts, http_client) {
            if let Some((bytes, ctype)) = fetch_tmdb_cover_bytes(
                dispatcher,
                cli,
                opts.tmdb_api_key,
                &card.media_kind,
                &card.tmdb_id,
                inputs.prefer_backdrop,
            )
            .await
            {
                card.poster_bytes = Some(bytes);
                card.poster_content_type = Some(ctype);
            }
        }
    }

    if card.poster_bytes.is_none() && !inputs.mp_cover_url.is_empty() {
        if let Some(cli) = http_client {
            if let Some((bytes, ctype)) =
                fetch_mp_cover_bytes(dispatcher, cli, inputs.mp_cover_url, inputs.prefer_backdrop)
                    .await
            {
                card.poster_bytes = Some(bytes);
                card.poster_content_type = Some(ctype);
            }
        }
    }

    if !inputs.prefer_backdrop && card.poster_bytes.is_none() {
        if let Some((bytes, ctype)) = inputs.uploaded_image.as_ref() {
            if !bytes.is_empty() {
                card.poster_bytes = Some(bytes.clone());
                card.poster_content_type = Some(*ctype);
            }
        }
    }

    if card.poster_bytes.is_none() {
        if let Some(srv) = srv_opt {
            fetch_emby_proxy_cover(dispatcher, srv, card, ids, inputs.prefer_backdrop).await;
        }
    }

    if card.poster_bytes.is_none() {
        if let Some((bytes, ctype)) = inputs.uploaded_image {
            if !bytes.is_empty() {
                card.poster_bytes = Some(bytes);
                card.poster_content_type = Some(ctype);
            }
        }
    }
}

async fn fetch_mp_cover_bytes(
    dispatcher: &IntegrationDispatcher,
    cli: &reqwest::Client,
    mp_cover_url: &str,
    prefer_backdrop: bool,
) -> Option<(Vec<u8>, &'static str)> {
    let (resolved_url, image_target) =
        if mp_cover_url.starts_with('/') && is_safe_tmdb_image_path(mp_cover_url) {
            let size = if prefer_backdrop { "w1280" } else { "w780" };
            (
                format!("https://image.tmdb.org/t/p/{}{}", size, mp_cover_url),
                IntegrationTarget::Tmdb,
            )
        } else if mp_cover_url.starts_with("http://") || mp_cover_url.starts_with("https://") {
            let target = if url::Url::parse(mp_cover_url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
                .is_some_and(|h| h == "image.tmdb.org" || h.ends_with(".tmdb.org"))
            {
                IntegrationTarget::Tmdb
            } else {
                IntegrationTarget::MoviePilot
            };
            (mp_cover_url.to_string(), target)
        } else {
            (String::new(), IntegrationTarget::MoviePilot)
        };
    if resolved_url.is_empty() {
        return None;
    }
    let cache_key = format!("mp_cover:{}", resolved_url);
    match fetch_cached_image_url(dispatcher, cli, image_target, &cache_key, &resolved_url).await {
        Ok((bytes, ctype)) if !bytes.is_empty() => Some((bytes, ctype)),
        _ => None,
    }
}

async fn fetch_emby_proxy_cover(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
    card: &mut EmbyMediaNotifyCard,
    ids: &EnrichIds<'_>,
    prefer_backdrop: bool,
) {
    let variants: &[(&str, u32)] = if prefer_backdrop {
        &[("Backdrop/0", 1280), ("Thumb", 1280), ("Primary", 780)]
    } else {
        &[("Primary", 780), ("Backdrop/0", 1280), ("Thumb", 1280)]
    };
    let mut candidate_ids: Vec<&str> = Vec::with_capacity(2);
    let trimmed_primary = ids.primary_id.trim();
    if is_valid_emby_item_id(trimmed_primary) {
        candidate_ids.push(trimmed_primary);
    }
    let trimmed_item = ids.item_id.trim();
    if is_valid_emby_item_id(trimmed_item) && trimmed_item != trimmed_primary {
        candidate_ids.push(trimmed_item);
    }
    for &(variant, max_w) in variants {
        for &candidate_id in &candidate_ids {
            if let Ok((bytes, ctype)) =
                proxy_emby_image_variant(dispatcher, srv, candidate_id, variant, max_w, 88).await
            {
                if !bytes.is_empty() {
                    card.poster_bytes = Some(bytes);
                    card.poster_content_type = Some(ctype);
                    return;
                }
            }
        }
    }
}
