use crate::api::services::webhooks::{
    handle_emby_inbound_webhook_service, verify_emby_webhook_secret,
};
use crate::api::{webhook_status, ApiState};
use crate::integrations::IntegrationDispatcher;
#[cfg(test)]
use crate::models::{AppConfig, SyncTask};
use axum::{
    body::to_bytes,
    extract::{FromRequest, Multipart, Query, Request, State},
    http::{header, StatusCode},
    response::IntoResponse,
};
use serde::Deserialize;
#[cfg(test)]
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
pub(super) struct EmbyWebhookQuery {
    #[serde(default)]
    token: String,
    #[serde(default)]
    server_id: String,
}

#[cfg(test)]
pub(super) fn collect_canonical_strm_roots(cfg: &AppConfig, tasks: &[SyncTask]) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut push_root = |raw: &Path| {
        if raw.as_os_str().is_empty() {
            return;
        }
        if let Ok(canon) = crate::path_utils::canonicalize_clean(raw) {
            if canon.is_dir() && !roots.iter().any(|r| crate::path_utils::path_eq(r, &canon)) {
                roots.push(canon);
            }
        }
    };
    let default_root = cfg.strm_defaults.default_strm_output_root.trim();
    if !default_root.is_empty() {
        push_root(Path::new(default_root));
    }
    for task in tasks {
        for root in crate::engine::SyncCoordinator::collect_task_strm_roots(task) {
            push_root(&root);
        }
    }
    roots
}

#[cfg(test)]
pub(super) fn resolve_confined_strm_path(
    candidate: &Path,
    canonical_roots: &[PathBuf],
) -> Option<(PathBuf, PathBuf)> {
    let meta = std::fs::symlink_metadata(candidate).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return None;
    }
    let canonical_target = crate::path_utils::canonicalize_clean(candidate).ok()?;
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
        .filter(|root| crate::path_utils::path_strictly_within(&canonical_target, root))
        .max_by_key(|root| root.components().count())?
        .clone();
    Some((matched_root, canonical_target))
}

const MAX_EMBY_WEBHOOK_JSON_BYTES: usize = 2 * 1024 * 1024;

fn normalize_uploaded_image_content_type(raw: Option<&str>) -> Option<&'static str> {
    let media = raw?.split(';').next()?.trim();
    if media.eq_ignore_ascii_case("image/jpeg") || media.eq_ignore_ascii_case("image/jpg") {
        Some("image/jpeg")
    } else if media.eq_ignore_ascii_case("image/png") {
        Some("image/png")
    } else if media.eq_ignore_ascii_case("image/webp") {
        Some("image/webp")
    } else if media.eq_ignore_ascii_case("image/gif") {
        Some("image/gif")
    } else {
        None
    }
}

async fn extract_emby_webhook_payload(
    st: &ApiState,
    req: Request,
) -> std::result::Result<(serde_json::Value, Option<(Vec<u8>, &'static str)>), StatusCode> {
    const MULTIPART_PREFIX: &str = "multipart/form-data";
    let is_multipart = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| {
            ct.trim_start()
                .get(..MULTIPART_PREFIX.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(MULTIPART_PREFIX))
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
        let is_payload_field = field.name().is_some_and(|name| {
            name.eq_ignore_ascii_case("data") || name.eq_ignore_ascii_case("payload")
        });
        let is_image_name = field
            .name()
            .is_some_and(|name| name.eq_ignore_ascii_case("image"));
        let normalized_ct = normalize_uploaded_image_content_type(field.content_type());
        if is_payload_field {
            let bytes = field.bytes().await.map_err(|_| StatusCode::BAD_REQUEST)?;
            if bytes.len() > MAX_EMBY_WEBHOOK_JSON_BYTES {
                return Err(StatusCode::PAYLOAD_TOO_LARGE);
            }
            payload = Some(
                serde_json::from_slice::<serde_json::Value>(&bytes)
                    .map_err(|_| StatusCode::BAD_REQUEST)?,
            );
        } else if uploaded_image.is_none() && (is_image_name || normalized_ct.is_some()) {
            let bytes = field.bytes().await.map_err(|_| StatusCode::BAD_REQUEST)?;
            if !bytes.is_empty() && bytes.len() <= IntegrationDispatcher::MAX_EMBY_POSTER_BYTES {
                let ctype = normalized_ct.unwrap_or("image/jpeg");
                uploaded_image = Some((bytes.to_vec(), ctype));
            }
        }
    }

    let payload = payload.ok_or(StatusCode::BAD_REQUEST)?;
    Ok((payload, uploaded_image))
}

/// Symedia-style Inbound Emby Webhook Callback (`library.new` & `library.deleted`)
pub(super) async fn handle_emby_inbound_webhook(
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

    let outcome =
        handle_emby_inbound_webhook_service(&st, &cfg, payload, uploaded_image, &q.server_id).await;
    webhook_status(outcome)
}
