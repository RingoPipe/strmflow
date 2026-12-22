use crate::api::drives::{clamp_log_field, DebounceWorkerGuard, WEBHOOK_LOG_CHANNEL_ID_MAX_CHARS};
use crate::api::{ApiState, DriveDebounceState};
use crate::integrations::reverse_map_emby_path;
use crate::models::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::api) enum WebhookOutcome {
    Ok,
    NoContent,
    Forbidden,
    ServiceUnavailable,
    InternalError,
}

pub(in crate::api) struct GdWebhookInput<'a> {
    pub resource_state: &'a str,
    pub channel_id: String,
    pub channel_token: &'a str,
}

fn validate_gd_webhook_token(
    st: &ApiState,
    expected_secret: &str,
    input: &GdWebhookInput<'_>,
) -> bool {
    let token_valid = !expected_secret.is_empty()
        && !input.channel_token.trim().is_empty()
        && (constant_time_eq(input.channel_token.as_bytes(), expected_secret.as_bytes())
            || st
                .webhook_grace
                .lock()
                .matches_grace_secret(input.channel_token));
    if token_valid {
        return true;
    }

    let suppressed_opt = st.webhook_grace.lock().should_log_auth_reject();
    if let Some(suppressed) = suppressed_opt {
        let clamped_channel_id =
            clamp_log_field(&input.channel_id, WEBHOOK_LOG_CHANNEL_ID_MAX_CHARS);
        tracing::warn!(
            channel_id = %clamped_channel_id,
            resource_state = %input.resource_state,
            token_present = !input.channel_token.trim().is_empty(),
            suppressed = suppressed,
            "Rejected Google Drive webhook request due to invalid X-Goog-Channel-Token"
        );
        let channel_label = if clamped_channel_id.is_empty() {
            "unknown"
        } else {
            &clamped_channel_id
        };
        let msg = if suppressed > 0 {
            format!(
                "拒绝了无效的 Google Push 回调请求（X-Goog-Channel-Token 校验失败，channel={}，期间已折叠 {} 次同类告警）",
                channel_label, suppressed
            )
        } else {
            format!(
                "拒绝了无效的 Google Push 回调请求（X-Goog-Channel-Token 校验失败，channel={}）",
                channel_label
            )
        };
        st.coord.emit_log("WARN", "GDWebhook", msg);
    }
    false
}

fn enqueue_gd_webhook_debounce(st: &ApiState, drive_id: &str) -> bool {
    let now = Instant::now();
    let mut map = st.webhook_debouncer.lock();
    if let Some(entry) = map.get_mut(drive_id) {
        entry.last_seen = now;
        entry.dirty = true;
        if entry.worker_active {
            false
        } else {
            entry.first_seen = now;
            entry.worker_active = true;
            true
        }
    } else {
        map.insert(
            drive_id.to_string(),
            DriveDebounceState {
                first_seen: now,
                last_seen: now,
                dirty: true,
                worker_active: true,
            },
        );
        true
    }
}

fn load_debounce_idle_secs(st: &ApiState, drive_id: &str) -> u64 {
    match st.coord.db.load_config() {
        Ok(cfg_now) => cfg_now.server.debounce_seconds.max(1),
        Err(err) => {
            tracing::error!(
                component = "webhook",
                kind = "load_config",
                drive_id = %drive_id,
                error = %err,
                "Webhook worker failed to load config; falling back to default debounce settings"
            );
            crate::metrics::record_background_error("webhook", "load_config");
            st.coord.emit_log(
                "ERROR",
                "GDWebhook",
                format!(
                    "Webhook 防抖器加载配置失败 ({})，将使用默认防抖参数: {}",
                    drive_id, err
                ),
            );
            ServerConfig::default().debounce_seconds.max(1)
        }
    }
}

async fn run_gd_webhook_debounce_loop(
    st_clone: ApiState,
    did: String,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
    mut guard: DebounceWorkerGuard,
) {
    loop {
        if *shutdown_rx.borrow() {
            break;
        }
        let idle_secs = load_debounce_idle_secs(&st_clone, &did);
        let idle_target = Duration::from_secs(idle_secs);
        let max_wait = Duration::from_secs(idle_secs.saturating_mul(3).clamp(30, 180));

        let (sleep_dur, should_run) = {
            let mut map = st_clone.webhook_debouncer.lock();
            let Some(entry) = map.get_mut(&did) else {
                guard.disarm();
                break;
            };
            let idle_elapsed = entry.last_seen.elapsed();
            let total_elapsed = entry.first_seen.elapsed();
            if idle_elapsed >= idle_target || total_elapsed >= max_wait {
                entry.dirty = false;
                (Duration::ZERO, true)
            } else {
                let rem_idle = idle_target.saturating_sub(idle_elapsed);
                let rem_max = max_wait.saturating_sub(total_elapsed);
                (rem_idle.min(rem_max), false)
            }
        };

        if !should_run {
            let sleep = tokio::time::sleep(sleep_dur.max(Duration::from_millis(100)));
            tokio::select! {
                _ = sleep => {}
                _ = shutdown_rx.wait_for(|&shutting_down| shutting_down) => {
                    break;
                }
            }
            continue;
        }

        if *shutdown_rx.borrow() {
            break;
        }

        let shutdown_ctrl = st_clone.coord.shutdown_linked_control();
        if let Err(e) = st_clone
            .coord
            .run_drive_incremental_sync_with_control(
                &did,
                "RealtimeWebhook",
                false,
                Some(shutdown_ctrl.control()),
            )
            .await
        {
            if !shutdown_ctrl.control().is_cancelled() {
                st_clone.coord.emit_log(
                    "ERROR",
                    "GDWebhook",
                    format!("实时增量同步异常 ({}): {}", did, e),
                );
            }
        }

        if *shutdown_rx.borrow() {
            break;
        }

        let mut map = st_clone.webhook_debouncer.lock();
        if let Some(entry) = map.get_mut(&did) {
            if entry.dirty {
                entry.first_seen = Instant::now();
                continue;
            }
        }
        map.remove(&did);
        guard.disarm();
        break;
    }
}

pub(in crate::api) async fn handle_gd_webhook_service(
    st: &ApiState,
    input: GdWebhookInput<'_>,
) -> WebhookOutcome {
    if *st.shutdown_rx.borrow() {
        return WebhookOutcome::ServiceUnavailable;
    }
    let cfg = match st.coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(
                "Google Drive webhook failed to load configuration; rejecting request fail-closed: {}",
                err
            );
            return WebhookOutcome::ServiceUnavailable;
        }
    };
    let expected_secret = cfg.server.gd_webhook_secret.trim();
    if !validate_gd_webhook_token(st, expected_secret, &input) {
        return WebhookOutcome::Forbidden;
    }

    let Ok(Some(drive)) = st.coord.db.find_drive_by_channel(&input.channel_id).await else {
        // Silently ignore unknown/expired channels without flooding logs.
        return WebhookOutcome::NoContent;
    };

    if input.resource_state == "sync" {
        st.coord.emit_log(
            "INFO",
            "GDWebhook",
            format!(
                "收到网盘 '{}' Google Push 握手确认信号 (channel={})",
                drive.drive_name, input.channel_id
            ),
        );
        return WebhookOutcome::Ok;
    }

    let did = drive.drive_id.clone();
    let should_spawn = enqueue_gd_webhook_debounce(st, &did);
    st.coord.emit_log(
        "DEBUG",
        "GDWebhook",
        format!(
            "收到网盘 '{}' Webhook 推送 (state={}, 队列状态={})",
            drive.drive_name,
            input.resource_state,
            if should_spawn {
                "启动防抖"
            } else {
                "延长防抖窗口"
            }
        ),
    );

    if should_spawn {
        let st_clone = st.clone();
        let shutdown_rx = st.shutdown_rx.clone();
        let guard = DebounceWorkerGuard::new(Arc::clone(&st.webhook_debouncer), did.clone());
        let mut tasks = st.webhook_tasks.lock();
        crate::metrics::reap_join_set_finished(&mut tasks, "webhook", Some(&st.coord));
        tasks.spawn(run_gd_webhook_debounce_loop(
            st_clone,
            did,
            shutdown_rx,
            guard,
        ));
    }
    WebhookOutcome::Ok
}

pub(in crate::api) fn verify_emby_webhook_secret(
    configured_secret: &str,
    provided_token: &str,
) -> bool {
    let expected = configured_secret.trim();
    if expected.is_empty() || provided_token.is_empty() {
        return false;
    }
    constant_time_eq(provided_token.as_bytes(), expected.as_bytes())
}

pub(in crate::api) fn is_emby_delete_excluded_with_case(
    local_p: &str,
    exclude_dirs: &str,
    case_insensitive: bool,
) -> bool {
    let clean_local = crate::path_utils::strip_windows_verbatim_prefix_str(local_p.trim());
    let norm_local = crate::path_utils::norm_slash_path_cow(&clean_local);
    if norm_local.is_empty() {
        return false;
    }
    let local_cmp = if case_insensitive {
        std::borrow::Cow::Owned(norm_local.to_lowercase())
    } else {
        norm_local
    };
    exclude_dirs
        .replace('；', ";")
        .split(';')
        .filter_map(|raw| {
            let clean_kw = crate::path_utils::strip_windows_verbatim_prefix_str(raw.trim());
            let norm_kw = crate::path_utils::norm_slash_path(&clean_kw);
            if norm_kw.is_empty() {
                None
            } else if case_insensitive {
                Some(norm_kw.to_lowercase())
            } else {
                Some(norm_kw)
            }
        })
        .any(|kw| local_cmp.contains(&kw))
}

pub(in crate::api) fn is_emby_delete_excluded(local_p: &str, exclude_dirs: &str) -> bool {
    is_emby_delete_excluded_with_case(local_p, exclude_dirs, cfg!(windows))
}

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
