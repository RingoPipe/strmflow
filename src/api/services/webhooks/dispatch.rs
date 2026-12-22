use super::is_emby_delete_excluded;
use super::validation::WebhookOutcome;
use crate::api::ApiState;
use crate::integrations::reverse_map_emby_path;
use crate::models::AppConfig;
use std::path::PathBuf;
use std::sync::Arc;

async fn dispatch_emby_library_new(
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
    let should_debounce = cfg.telegram.enabled
        && cfg.telegram.notify_emby_event
        && cfg.telegram.emby_aggregate_window_secs > 0
        && base_card.media_kind == "episode"
        && base_card.season_number.is_some()
        && !base_card.episode_numbers.is_empty();

    if should_debounce {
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

async fn dispatch_emby_library_deleted(
    st: &ApiState,
    cfg: &AppConfig,
    payload: &serde_json::Value,
    item_path: &str,
    server_id_hint: Option<&str>,
) -> WebhookOutcome {
    let hints = crate::integrations::extract_emby_webhook_server_hints(payload, server_id_hint);
    if matches!(
        crate::integrations::resolve_emby_webhook_server(&cfg.emby_servers, hints),
        crate::integrations::EmbyServerResolution::ExplicitServerUnknown
    ) {
        st.coord.emit_log(
            "WARN",
            "EmbyDeleteSync",
            format!(
                "已忽略未知或已停用服务器 '{}' 的 Emby 删除事件：{}",
                server_id_hint.unwrap_or_default(),
                item_path
            ),
        );
        return WebhookOutcome::Ok;
    }

    let local_p = reverse_map_emby_path(
        item_path,
        &cfg.emby_servers,
        hints.server_id_hint,
        hints.payload_server_id,
        hints.payload_server_name,
    );
    if is_emby_delete_excluded(&local_p, &cfg.emby_webhook.sync_delete_exclude_dirs) {
        return WebhookOutcome::Ok;
    }

    let pb = PathBuf::from(&local_p);
    let is_strm_candidate = pb
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("strm"))
        .unwrap_or(false);
    if !is_strm_candidate {
        return WebhookOutcome::Ok;
    }

    match st
        .coord
        .handle_emby_strm_delete(cfg, &pb, &st.blocking_fs_semaphore)
        .await
    {
        Ok(crate::engine::EmbyDeleteOutcome::Deleted(canonical_strm)) => {
            st.coord.emit_log(
                "INFO",
                "EmbyDeleteSync",
                format!(
                    "已响应 Emby 删除事件清理本地 STRM：{}",
                    canonical_strm.display()
                ),
            );
            WebhookOutcome::Ok
        }
        Ok(crate::engine::EmbyDeleteOutcome::Rejected) => {
            st.coord.emit_log(
                "WARN",
                "EmbyDeleteSync",
                format!("已拒绝删除未落在配置 STRM 根目录内的路径：{}", local_p),
            );
            WebhookOutcome::Ok
        }
        Ok(crate::engine::EmbyDeleteOutcome::SemaphoreClosed) => {
            st.coord.emit_log(
                "WARN",
                "EmbyDeleteSync",
                format!(
                    "文件系统并发队列已关闭，无法处理 Emby 删除事件：{}",
                    local_p
                ),
            );
            WebhookOutcome::ServiceUnavailable
        }
        Ok(crate::engine::EmbyDeleteOutcome::TimedOut { stage }) => {
            st.coord.emit_log(
                "WARN",
                "EmbyDeleteSync",
                format!("处理 Emby 删除事件超时（阶段 {}）：{}", stage, local_p),
            );
            WebhookOutcome::ServiceUnavailable
        }
        Ok(crate::engine::EmbyDeleteOutcome::ShuttingDown) => {
            st.coord.emit_log(
                "WARN",
                "EmbyDeleteSync",
                format!("服务正在关闭，已中止 Emby 删除事件：{}", local_p),
            );
            WebhookOutcome::ServiceUnavailable
        }
        Ok(crate::engine::EmbyDeleteOutcome::IoError { operation, message }) => {
            st.coord.emit_log(
                "ERROR",
                "EmbyDeleteSync",
                format!(
                    "处理 Emby 删除事件时发生文件系统 I/O 错误（{}，{}）：{}",
                    operation, local_p, message
                ),
            );
            WebhookOutcome::InternalError
        }
        Ok(
            crate::engine::EmbyDeleteOutcome::CircuitBreakerTriggered { .. }
            | crate::engine::EmbyDeleteOutcome::NotFound,
        ) => WebhookOutcome::Ok,
        Err(err) => {
            st.coord.emit_log(
                "ERROR",
                "EmbyDeleteSync",
                format!("处理 Emby 删除事件失败（{}）：{}", local_p, err),
            );
            WebhookOutcome::ServiceUnavailable
        }
    }
}

pub(in crate::api) async fn handle_emby_inbound_webhook_service(
    st: &ApiState,
    cfg: &AppConfig,
    payload: serde_json::Value,
    uploaded_image: Option<(Vec<u8>, &'static str)>,
    server_id: &str,
) -> WebhookOutcome {
    let event_name = payload
        .get("Event")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let item_name = payload
        .pointer("/Item/Name")
        .and_then(|v| v.as_str())
        .unwrap_or("未知媒体");
    let item_path = payload
        .pointer("/Item/Path")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();

    st.coord.emit_log(
        "INFO",
        "EmbyWebhook",
        format!(
            "收到 Emby 回调事件 '{}'：{} ({})",
            event_name, item_name, item_path
        ),
    );

    let server_id_hint = Some(server_id.trim()).filter(|s| !s.is_empty());

    if event_name == "library.new" && cfg.emby_webhook.push_library_new_to_notify {
        dispatch_emby_library_new(st, cfg, payload, uploaded_image, server_id_hint).await;
        return WebhookOutcome::Ok;
    }

    if event_name.contains("deleted")
        && cfg.emby_webhook.sync_delete_enabled
        && !item_path.is_empty()
    {
        return dispatch_emby_library_deleted(st, cfg, &payload, &item_path, server_id_hint).await;
    }

    WebhookOutcome::Ok
}
