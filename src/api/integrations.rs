use super::config::{merge_preserved_headers, target_origin_matches, wechat_origin_matches};
use super::{default_true_fn, err_resp, fm_err, internal_err, ApiResult, ApiState};
use crate::filemanager;
use crate::integrations::{EmbyManualRefreshOptions, EmbyTestResult, IntegrationDispatcher};
use crate::metadata::gc_after_strm_deleted;
use crate::models::*;
use axum::{
    body::to_bytes,
    extract::{FromRequest, Multipart, Query, Request, State},
    http::{header, StatusCode},
    response::IntoResponse,
    routing::post,
    Json, Router,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route("/emby/test", post(test_emby_connection))
        .route("/emby/force-refresh", post(emby_force_refresh))
        .route("/test/rclone", post(test_rclone_target))
        .route(
            "/actions/rclone-full-refresh",
            post(action_rclone_full_refresh),
        )
        .route(
            "/actions/sync-all-incremental",
            post(action_sync_all_incremental),
        )
        .route("/test/alist", post(test_alist_target))
        .route("/test/mount-check", post(test_mount_rule))
        .route("/test/notify", post(test_message_notify))
        .route("/test/outbound-webhook", post(test_outbound_webhook))
        .route("/test/regex-preview", post(preview_regex_rules))
}

pub(super) fn public_router() -> Router<ApiState> {
    Router::new().route("/api/webhook/emby", post(handle_emby_inbound_webhook))
}

async fn test_emby_connection(
    State(st): State<ApiState>,
    Json(mut srv): Json<EmbyServerConfig>,
) -> ApiResult<EmbyTestResult> {
    if srv.api_key.trim().is_empty() {
        if let Ok(existing) = st.coord.db.load_config() {
            if let Some(prev) = existing.emby_servers.iter().find(|e| e.id == srv.id) {
                if target_origin_matches(&srv.host, &prev.host) {
                    srv.api_key = prev.api_key.clone();
                }
            }
        }
    }
    let res = st
        .coord
        .dispatcher
        .test_emby_server(&srv)
        .await
        .map_err(internal_err)?;
    st.coord.emit_log(
        "SUCCESS",
        "EmbyTest",
        format!(
            "Emby '{}' 连接成功：{} v{}（共 {} 个媒体库）",
            srv.name,
            res.server_name,
            res.version,
            res.libraries.len()
        ),
    );
    Ok(Json(res))
}

#[derive(Deserialize)]
struct EmbyForceRefreshReq {
    pub server_id: Option<String>,
    pub target_path: String,
    #[serde(default)]
    pub replace_all_metadata: bool,
    #[serde(default = "default_true_fn")]
    pub replace_all_images: bool,
    #[serde(default)]
    pub sync_external_subtitles: bool,
    #[serde(default)]
    pub extract_missing_media_info: bool,
}

async fn emby_force_refresh(
    State(st): State<ApiState>,
    Json(req): Json<EmbyForceRefreshReq>,
) -> ApiResult<serde_json::Value> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let msgs = st
        .coord
        .dispatcher
        .manual_force_refresh_emby_with_options(
            &cfg.emby_servers,
            req.server_id.as_deref().filter(|s| !s.is_empty()),
            req.target_path.trim(),
            EmbyManualRefreshOptions {
                replace_all_metadata: req.replace_all_metadata,
                replace_all_images: req.replace_all_images,
                sync_external_subtitles: req.sync_external_subtitles,
                extract_missing_media_info: req.extract_missing_media_info,
            },
        )
        .await
        .map_err(internal_err)?;
    for m in &msgs {
        st.coord.emit_log("SUCCESS", "EmbyForceRefresh", m.clone());
    }
    Ok(Json(json!({ "results": msgs })))
}

#[derive(Deserialize)]
struct EmbyWebhookQuery {
    #[serde(default)]
    token: String,
}

fn verify_emby_webhook_secret(configured_secret: &str, provided_token: &str) -> bool {
    let expected = configured_secret.trim();
    if expected.is_empty() || provided_token.is_empty() {
        return false;
    }
    constant_time_eq(provided_token.as_bytes(), expected.as_bytes())
}

fn collect_canonical_strm_roots(cfg: &AppConfig, tasks: &[SyncTask]) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut push_root = |raw: &str| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Ok(canon) = std::fs::canonicalize(trimmed) {
            if canon.is_dir() && !roots.contains(&canon) {
                roots.push(canon);
            }
        }
    };
    push_root(&cfg.strm_defaults.default_strm_output_root);
    for task in tasks {
        push_root(&task.strm_output_dir);
    }
    roots
}

fn resolve_confined_strm_path(
    candidate: &Path,
    canonical_roots: &[PathBuf],
) -> Option<(PathBuf, PathBuf)> {
    let meta = std::fs::symlink_metadata(candidate).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return None;
    }
    let canonical_target = std::fs::canonicalize(candidate).ok()?;
    if !canonical_target.is_file() {
        return None;
    }
    let is_strm = canonical_target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("strm"))
        .unwrap_or(false);
    if !is_strm {
        return None;
    }
    let matched_root = canonical_roots
        .iter()
        .filter(|root| canonical_target.starts_with(root) && canonical_target != **root)
        .max_by_key(|root| root.components().count())?
        .clone();
    Some((matched_root, canonical_target))
}

const MAX_EMBY_WEBHOOK_JSON_BYTES: usize = 2 * 1024 * 1024;

fn normalize_uploaded_image_content_type(raw: Option<&str>) -> Option<&'static str> {
    let media = raw?.split(';').next()?.trim().to_ascii_lowercase();
    match media.as_str() {
        "image/jpeg" | "image/jpg" => Some("image/jpeg"),
        "image/png" => Some("image/png"),
        "image/webp" => Some("image/webp"),
        "image/gif" => Some("image/gif"),
        _ => None,
    }
}

async fn extract_emby_webhook_payload(
    st: &ApiState,
    req: Request,
) -> std::result::Result<(serde_json::Value, Option<(Vec<u8>, &'static str)>), StatusCode> {
    let is_multipart = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| {
            ct.trim_start()
                .to_ascii_lowercase()
                .starts_with("multipart/form-data")
        });

    if !is_multipart {
        let bytes = to_bytes(req.into_body(), MAX_EMBY_WEBHOOK_JSON_BYTES)
            .await
            .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
        let payload = serde_json::from_slice::<serde_json::Value>(&bytes)
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        return Ok((payload, None));
    }

    let mut multipart = Multipart::from_request(req, st)
        .await
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let mut payload: Option<serde_json::Value> = None;
    let mut uploaded_image: Option<(Vec<u8>, &'static str)> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|_| StatusCode::BAD_REQUEST)?
    {
        let field_name = field.name().unwrap_or_default().to_string();
        let field_ct = field.content_type().map(String::from);
        if field_name.eq_ignore_ascii_case("data") || field_name.eq_ignore_ascii_case("payload") {
            let bytes = field.bytes().await.map_err(|_| StatusCode::BAD_REQUEST)?;
            if bytes.len() > MAX_EMBY_WEBHOOK_JSON_BYTES {
                return Err(StatusCode::PAYLOAD_TOO_LARGE);
            }
            payload = Some(
                serde_json::from_slice::<serde_json::Value>(&bytes)
                    .map_err(|_| StatusCode::BAD_REQUEST)?,
            );
        } else if uploaded_image.is_none()
            && (field_name.eq_ignore_ascii_case("image")
                || normalize_uploaded_image_content_type(field_ct.as_deref()).is_some())
        {
            let bytes = field.bytes().await.map_err(|_| StatusCode::BAD_REQUEST)?;
            if !bytes.is_empty() && bytes.len() <= IntegrationDispatcher::MAX_EMBY_POSTER_BYTES {
                let ctype = normalize_uploaded_image_content_type(field_ct.as_deref())
                    .unwrap_or("image/jpeg");
                uploaded_image = Some((bytes.to_vec(), ctype));
            }
        }
    }

    let payload = payload.ok_or(StatusCode::BAD_REQUEST)?;
    Ok((payload, uploaded_image))
}

/// Symedia-style Inbound Emby Webhook Callback (`library.new` & `library.deleted`)
async fn handle_emby_inbound_webhook(
    State(st): State<ApiState>,
    Query(q): Query<EmbyWebhookQuery>,
    req: Request,
) -> impl IntoResponse {
    let cfg = match st.coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(
                "Emby webhook failed to load configuration; rejecting request fail-closed: {}",
                err
            );
            return StatusCode::SERVICE_UNAVAILABLE;
        }
    };
    if !verify_emby_webhook_secret(&cfg.emby_webhook.callback_secret, &q.token) {
        return StatusCode::FORBIDDEN;
    }

    let (payload, uploaded_image) = match extract_emby_webhook_payload(&st, req).await {
        Ok(extracted) => extracted,
        Err(status) => return status,
    };

    let event_name = payload
        .get("Event")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let item_name = payload
        .pointer("/Item/Name")
        .and_then(|v| v.as_str())
        .unwrap_or("未知媒体");
    let item_path = payload
        .pointer("/Item/Path")
        .and_then(|v| v.as_str())
        .unwrap_or_default();

    st.coord.emit_log(
        "INFO",
        "EmbyWebhook",
        format!(
            "收到 Emby 回调事件 '{}'：{} ({})",
            event_name, item_name, item_path
        ),
    );

    if event_name == "library.new" && cfg.emby_webhook.push_library_new_to_notify {
        let card = st
            .coord
            .dispatcher
            .enrich_emby_media_card(&cfg.emby_servers, &payload, uploaded_image)
            .await;
        let results = st
            .coord
            .dispatcher
            .broadcast_emby_media_notification(&cfg, &st.coord.gdrive.get_client(), &card)
            .await;
        if !results.is_empty() {
            st.coord.emit_log(
                "INFO",
                "EmbyWebhook",
                format!("Emby 入库通知派发结果：{}", results.join(" | ")),
            );
        }
    } else if event_name.contains("deleted")
        && cfg.emby_webhook.sync_delete_enabled
        && !item_path.is_empty()
    {
        // Reverse map Emby path back to StrmFlow local STRM path
        let mut local_p = item_path.replace('\\', "/");
        if let Some(srv) = cfg.emby_servers.first() {
            for r in &srv.path_mappings {
                let to = r.to_prefix.trim().replace('\\', "/");
                let from = r.from_prefix.trim().replace('\\', "/");
                if !to.is_empty() && local_p.starts_with(&to) {
                    local_p = format!("{}{}", from.trim_end_matches('/'), &local_p[to.len()..]);
                    break;
                }
            }
        }
        let excluded = cfg
            .emby_webhook
            .sync_delete_exclude_dirs
            .replace('；', ";")
            .split(';')
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .any(|kw| local_p.contains(kw));
        if !excluded {
            let pb = PathBuf::from(&local_p);
            let is_strm_candidate = pb
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("strm"))
                .unwrap_or(false);
            if is_strm_candidate {
                let tasks = st.coord.db.list_tasks().await.unwrap_or_default();
                let Ok(fs_permit) = Arc::clone(&st.blocking_fs_semaphore).acquire_owned().await
                else {
                    return StatusCode::SERVICE_UNAVAILABLE;
                };
                enum EmbyDeleteOutcome {
                    Deleted(PathBuf),
                    NotFound,
                    Rejected,
                }
                let cfg_bg = cfg.clone();
                let outcome = tokio::task::spawn_blocking(move || {
                    let _permit = fs_permit;
                    let allowed_roots = collect_canonical_strm_roots(&cfg_bg, &tasks);
                    if let Some((matched_root, canonical_strm)) =
                        resolve_confined_strm_path(&pb, &allowed_roots)
                    {
                        if std::fs::remove_file(&canonical_strm).is_ok() {
                            let _ = gc_after_strm_deleted(
                                &matched_root,
                                &canonical_strm,
                                false,
                                false,
                                false,
                            );
                            EmbyDeleteOutcome::Deleted(canonical_strm)
                        } else {
                            EmbyDeleteOutcome::NotFound
                        }
                    } else {
                        EmbyDeleteOutcome::Rejected
                    }
                })
                .await;
                match outcome {
                    Ok(EmbyDeleteOutcome::Deleted(canonical_strm)) => {
                        st.coord.emit_log(
                            "INFO",
                            "EmbyDeleteSync",
                            format!(
                                "已响应 Emby 删除事件清理本地 STRM：{}",
                                canonical_strm.display()
                            ),
                        );
                    }
                    Ok(EmbyDeleteOutcome::Rejected) => {
                        st.coord.emit_log(
                            "WARN",
                            "EmbyDeleteSync",
                            format!("已拒绝删除未落在配置 STRM 根目录内的路径：{}", local_p),
                        );
                    }
                    Ok(EmbyDeleteOutcome::NotFound) | Err(_) => {}
                }
            }
        }
    }

    StatusCode::OK
}

async fn test_rclone_target(
    State(st): State<ApiState>,
    Json(mut target): Json<RcloneTarget>,
) -> ApiResult<serde_json::Value> {
    if target.clear_password {
        target.password.clear();
    } else if target.password.trim().is_empty() {
        if let Ok(existing) = st.coord.db.load_config() {
            if let Some(prev) = existing.rclone_targets.iter().find(|e| e.id == target.id) {
                if target_origin_matches(&target.host, &prev.host) {
                    target.password = prev.password.clone();
                }
            }
        }
    }
    let msg = st
        .coord
        .dispatcher
        .test_or_full_refresh_rclone(&target, false)
        .await
        .map_err(internal_err)?;
    st.coord.emit_log("SUCCESS", "RcloneTest", msg.clone());
    Ok(Json(json!({ "message": msg })))
}

async fn action_rclone_full_refresh(State(st): State<ApiState>) -> ApiResult<serde_json::Value> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let results = st
        .coord
        .dispatcher
        .full_refresh_rclone_targets(&cfg.rclone_targets)
        .await;
    if results.is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "未配置任何已启用的 Rclone 实例",
        ));
    }
    for r in &results {
        st.coord.emit_log("INFO", "QuickAction", r.clone());
    }
    Ok(Json(json!({ "results": results })))
}

async fn action_sync_all_incremental(State(st): State<ApiState>) -> ApiResult<serde_json::Value> {
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "Server is shutting down",
        ));
    }
    let drives = st.coord.db.list_drives().await.map_err(internal_err)?;
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "Server is shutting down",
        ));
    }
    let drives_to_sync: Vec<String> = drives
        .into_iter()
        .filter(|d| !d.start_page_token.is_empty())
        .map(|d| d.drive_id)
        .collect();
    let triggered = drives_to_sync.len();
    if triggered > 0 {
        let coord = st.coord.clone();
        let sem = Arc::clone(&st.sync_all_semaphore);
        let mut shutdown_rx = st.shutdown_rx.clone();
        let spawned = st.spawn_background_task(async move {
            let mut drive_tasks = tokio::task::JoinSet::new();
            for did in drives_to_sync {
                if *shutdown_rx.borrow() || coord.is_shutting_down() {
                    break;
                }
                let permit = tokio::select! {
                    biased;
                    _ = crate::engine::wait_for_shutdown(&mut shutdown_rx) => break,
                    res = Arc::clone(&sem).acquire_owned() => match res {
                        Ok(permit) => permit,
                        Err(_) => break,
                    }
                };
                if *shutdown_rx.borrow() || coord.is_shutting_down() {
                    drop(permit);
                    break;
                }
                let coord = coord.clone();
                drive_tasks.spawn(async move {
                    let _permit = permit;
                    let _ = coord
                        .run_drive_incremental_sync(&did, "QuickActionSyncAll", false)
                        .await;
                });
            }
            while drive_tasks.join_next().await.is_some() {}
        });
        if !spawned {
            return Err(err_resp(
                StatusCode::SERVICE_UNAVAILABLE,
                "Server is shutting down",
            ));
        }
    }
    Ok(Json(json!({
        "triggered_drives": triggered,
        "message": format!("已触发 {} 个网盘底座执行增量游标追赶", triggered)
    })))
}

async fn test_alist_target(
    State(st): State<ApiState>,
    Json(mut target): Json<AlistTarget>,
) -> ApiResult<serde_json::Value> {
    if target.token.trim().is_empty() {
        if let Ok(existing) = st.coord.db.load_config() {
            if let Some(prev) = existing.alist_targets.iter().find(|e| e.id == target.id) {
                if target_origin_matches(&target.host, &prev.host) {
                    target.token = prev.token.clone();
                }
            }
        }
    }
    let msg = st
        .coord
        .dispatcher
        .test_alist(&target)
        .await
        .map_err(internal_err)?;
    st.coord.emit_log("SUCCESS", "AlistTest", msg.clone());
    Ok(Json(json!({ "message": msg })))
}

async fn test_mount_rule(
    State(st): State<ApiState>,
    Json(rule): Json<CloudStatusRule>,
) -> ApiResult<serde_json::Value> {
    let policy = filemanager::MountSignFilePolicy::from_coordinator(&st.coord);
    let msg = st
        .coord
        .dispatcher
        .check_mount_rule_with_policy(&rule, policy)
        .await
        .map_err(fm_err)?;
    st.coord.emit_log("SUCCESS", "MountProbe", msg.clone());
    Ok(Json(json!({ "message": msg })))
}

#[derive(Deserialize)]
struct TestNotifyReq {
    pub channel: String, // "telegram" | "wechat" | "custom"
    pub config: AppConfig,
}

async fn test_message_notify(
    State(st): State<ApiState>,
    Json(mut req): Json<TestNotifyReq>,
) -> ApiResult<serde_json::Value> {
    if let Ok(existing) = st.coord.db.load_config() {
        if req.config.telegram.bot_token.trim().is_empty() {
            req.config.telegram.bot_token = existing.telegram.bot_token;
        }
        if wechat_origin_matches(&req.config.wechat.proxy_url, &existing.wechat.proxy_url) {
            if req.config.wechat.appsecret.trim().is_empty() {
                req.config.wechat.appsecret = existing.wechat.appsecret;
            }
            if req.config.wechat.bot_webhook_key.trim().is_empty() {
                req.config.wechat.bot_webhook_key = existing.wechat.bot_webhook_key;
            }
        }
        if target_origin_matches(&req.config.custom_notify.url, &existing.custom_notify.url) {
            merge_preserved_headers(
                &mut req.config.custom_notify.headers,
                &existing.custom_notify.headers,
            );
        }
    }
    let title = "StrmFlow 通知管道连通性测试";
    let content = format!(
        "这是一条来自 StrmFlow 控制台的测试通知。\n时间：{}",
        Utc::now().to_rfc3339()
    );
    let msg = match req.channel.as_str() {
        "telegram" => {
            let cli = if req.config.telegram.use_google_proxy {
                st.coord.gdrive.get_client()
            } else {
                st.coord.dispatcher.lan_client.clone()
            };
            st.coord
                .dispatcher
                .send_telegram(
                    &cli,
                    &req.config.telegram,
                    &format!("{}\n{}", title, content),
                )
                .await
                .map_err(internal_err)?
        }
        "wechat" => st
            .coord
            .dispatcher
            .send_wechat(&req.config.wechat, &format!("{}\n{}", title, content))
            .await
            .map_err(internal_err)?,
        _ => st
            .coord
            .dispatcher
            .send_custom_notify(&req.config.custom_notify, title, &content)
            .await
            .map_err(internal_err)?,
    };
    st.coord.emit_log("SUCCESS", "NotifyTest", msg.clone());
    Ok(Json(json!({ "message": msg })))
}

#[derive(Deserialize)]
struct TestOutboundWebhookReq {
    pub hook: OutboundWebhookConfig,
    pub test_path: String,
    #[serde(default = "default_create_action")]
    pub action: String,
}
fn default_create_action() -> String {
    "create".to_string()
}

async fn test_outbound_webhook(
    State(st): State<ApiState>,
    Json(req): Json<TestOutboundWebhookReq>,
) -> ApiResult<serde_json::Value> {
    st.coord
        .dispatcher
        .validate_outbound_url(req.hook.url.trim())
        .map_err(internal_err)?;
    let mut hook = req.hook;
    if hook.clear_secret {
        hook.secret.clear();
    }
    if let Ok(existing) = st.coord.db.load_config() {
        if let Some(prev) = existing.outbound_webhooks.iter().find(|e| e.id == hook.id) {
            if target_origin_matches(&hook.url, &prev.url) {
                if !hook.clear_secret && hook.secret.trim().is_empty() {
                    hook.secret = prev.secret.clone();
                }
                merge_preserved_headers(&mut hook.headers, &prev.headers);
            }
        }
    }
    hook.enabled = true;
    let ev = DownstreamChangeEvent {
        action: req.action,
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: req.test_path.clone(),
        local_path: req.test_path,
        file_size: 1_073_741_824,
    };
    let logs = st
        .coord
        .dispatcher
        .notify_outbound_webhooks(&[hook], "Manual-Test", "test_drive", &[ev], &[])
        .await;
    for l in &logs {
        st.coord.emit_log("INFO", "WebhookTest", l.clone());
    }
    Ok(Json(json!({ "results": logs })))
}

#[derive(Deserialize)]
struct RegexPreviewReq {
    pub sample_path: String,
    #[serde(default)]
    pub shared_rules: Vec<RegexMappingRule>,
    #[serde(default)]
    pub rules: Vec<RegexMappingRule>,
    #[serde(default)]
    pub prefix_rules: Vec<PathRule>,
}

async fn preview_regex_rules(Json(req): Json<RegexPreviewReq>) -> ApiResult<serde_json::Value> {
    for (idx, r) in req.shared_rules.iter().chain(req.rules.iter()).enumerate() {
        if !r.regex.trim().is_empty() {
            if let Err(e) = regex::Regex::new(r.regex.trim()) {
                return Err(err_resp(
                    StatusCode::BAD_REQUEST,
                    format!("第 {} 条正则表达式语法错误: {}", idx + 1, e),
                ));
            }
        }
    }
    let (out, matched) = IntegrationDispatcher::apply_combined_mappings(
        &req.sample_path,
        &req.shared_rules,
        &req.rules,
        &req.prefix_rules,
    );
    Ok(Json(json!({
        "output_path": out,
        "matched": matched
    })))
}

#[cfg(test)]
#[path = "tests/integrations.rs"]
mod tests;
