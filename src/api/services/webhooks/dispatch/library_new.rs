use crate::api::ApiState;
use crate::models::AppConfig;
use std::sync::Arc;

fn should_debounce_emby_episode(
    cfg: &AppConfig,
    base_card: &crate::integrations::EmbyMediaNotifyCard,
) -> bool {
    cfg.telegram.enabled
        && cfg.telegram.notify_emby_event
        && cfg.telegram.emby_aggregate_window_secs > 0
        && base_card.media_kind == "episode"
        && base_card.season_number.is_some()
        && !base_card.episode_numbers.is_empty()
}

pub(super) async fn dispatch_emby_library_new(
    st: &ApiState,
    cfg: &AppConfig,
    payload: serde_json::Value,
    uploaded_image: Option<(Vec<u8>, &'static str)>,
    server_id_hint: Option<&str>,
) {
    let public_link = crate::integrations::select_emby_public_link_for_webhook(
        &cfg.emby_servers,
        &payload,
        server_id_hint,
    );
    let (base_card, _, _) = crate::integrations::parse_emby_media_card_from_payload_with_mp(
        &payload,
        public_link,
        None,
        Some(&cfg.moviepilot),
    );

    if should_debounce_emby_episode(cfg, &base_card) {
        st.coord
            .dispatcher
            .enqueue_deferred_emby_media_notification(
                crate::integrations::DeferredEmbyBatchInput {
                    cfg: cfg.clone(),
                    proxy_client: st.coord.gdrive.get_client(),
                    card: base_card,
                    payload,
                    uploaded_image,
                    db: Some(st.coord.db.clone()),
                    blocking_fs_semaphore: Some(Arc::clone(&st.blocking_fs_semaphore)),
                    local_cover_timeout: None,
                    server_id_hint: server_id_hint.map(str::to_string),
                },
            );
        st.coord.emit_log(
            "INFO",
            "EmbyWebhook",
            format!(
                "Emby 入库通知已进入同季防抖聚合队列（窗口 {}s）",
                cfg.telegram.emby_aggregate_window_secs.min(30)
            ),
        );
        return;
    }

    let local_roots = crate::integrations::resolve_emby_local_roots(Some(&st.coord.db), cfg).await;
    let cover_opts = crate::integrations::EmbyCoverFetchOptions {
        poster_style: &cfg.telegram.emby_poster_style,
        tmdb_api_key: &cfg.telegram.tmdb_api_key,
        local_roots: &local_roots,
        moviepilot: Some(&cfg.moviepilot),
        blocking_fs_semaphore: Some(Arc::clone(&st.blocking_fs_semaphore)),
        local_cover_timeout: None,
    };
    let http_cli = if cfg.telegram.use_google_proxy {
        st.coord.gdrive.get_client()
    } else {
        st.coord.dispatcher.lan_client.clone()
    };
    let card = st
        .coord
        .dispatcher
        .enrich_emby_media_card_with_options(
            &cfg.emby_servers,
            &payload,
            uploaded_image,
            Some(&http_cli),
            Some(&cover_opts),
            server_id_hint,
        )
        .await;
    let results = st
        .coord
        .dispatcher
        .broadcast_emby_media_notification(cfg, &st.coord.gdrive.get_client(), &card)
        .await;
    if !results.is_empty() {
        st.coord.emit_log(
            "INFO",
            "EmbyWebhook",
            format!("Emby 入库通知派发结果：{}", results.join(" | ")),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integrations::EmbyMediaNotifyCard;

    fn episode_card() -> EmbyMediaNotifyCard {
        EmbyMediaNotifyCard {
            media_kind: "episode".into(),
            season_number: Some(1),
            episode_numbers: vec![2],
            ..Default::default()
        }
    }

    #[test]
    fn should_debounce_emby_episode_requires_all_config_and_card_conditions() {
        let mut cfg = AppConfig::default();
        cfg.telegram.enabled = true;
        cfg.telegram.notify_emby_event = true;
        cfg.telegram.emby_aggregate_window_secs = 10;

        let card = episode_card();
        assert!(should_debounce_emby_episode(&cfg, &card));

        let mut c = cfg.clone();
        c.telegram.enabled = false;
        assert!(!should_debounce_emby_episode(&c, &card));

        let mut c = cfg.clone();
        c.telegram.notify_emby_event = false;
        assert!(!should_debounce_emby_episode(&c, &card));

        let mut c = cfg.clone();
        c.telegram.emby_aggregate_window_secs = 0;
        assert!(!should_debounce_emby_episode(&c, &card));

        let mut movie = card.clone();
        movie.media_kind = "movie".into();
        assert!(!should_debounce_emby_episode(&cfg, &movie));

        let mut no_season = card.clone();
        no_season.season_number = None;
        assert!(!should_debounce_emby_episode(&cfg, &no_season));

        let mut no_eps = card;
        no_eps.episode_numbers.clear();
        assert!(!should_debounce_emby_episode(&cfg, &no_eps));
    }
}
