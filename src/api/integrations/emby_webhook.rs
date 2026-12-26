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
const MAX_EMBY_WEBHOOK_MULTIPART_FIELDS: usize = 16;
const MAX_EMBY_WEBHOOK_MULTIPART_TOTAL_BYTES: usize =
    MAX_EMBY_WEBHOOK_JSON_BYTES + IntegrationDispatcher::MAX_EMBY_POSTER_BYTES + 256 * 1024;
const MAX_EMBY_WEBHOOK_SERVER_ID_BYTES: usize = 128;

fn is_valid_webhook_server_id(server_id: &str) -> bool {
    server_id.len() <= MAX_EMBY_WEBHOOK_SERVER_ID_BYTES && !server_id.chars().any(char::is_control)
}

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

async fn read_bounded_multipart_field(
    field: &mut axum::extract::multipart::Field<'_>,
    max_field_bytes: usize,
    total_read: &mut usize,
    discard_when_over_field_limit: bool,
) -> std::result::Result<Option<Vec<u8>>, StatusCode> {
    let mut buf = Vec::new();
    let mut dropped = false;
    while let Some(chunk) = field.chunk().await.map_err(|e| e.status())? {
        *total_read = total_read.saturating_add(chunk.len());
        if *total_read > MAX_EMBY_WEBHOOK_MULTIPART_TOTAL_BYTES {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
        if dropped {
            continue;
        }
        if buf.len().saturating_add(chunk.len()) > max_field_bytes {
            if discard_when_over_field_limit {
                buf.clear();
                buf.shrink_to_fit();
                dropped = true;
                continue;
            }
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
        buf.extend_from_slice(&chunk);
    }
    if dropped {
        Ok(None)
    } else {
        Ok(Some(buf))
    }
}

async fn drain_bounded_multipart_field(
    field: &mut axum::extract::multipart::Field<'_>,
    total_read: &mut usize,
) -> std::result::Result<(), StatusCode> {
    while let Some(chunk) = field.chunk().await.map_err(|e| e.status())? {
        *total_read = total_read.saturating_add(chunk.len());
        if *total_read > MAX_EMBY_WEBHOOK_MULTIPART_TOTAL_BYTES {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
    }
    Ok(())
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

    if let Some(content_len) = req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<usize>().ok())
    {
        if content_len > MAX_EMBY_WEBHOOK_MULTIPART_TOTAL_BYTES {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
    }

    let mut multipart = Multipart::from_request(req, st)
        .await
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let mut payload: Option<serde_json::Value> = None;
    let mut uploaded_image: Option<(Vec<u8>, &'static str)> = None;
    let mut field_count = 0usize;
    let mut total_read = 0usize;

    while let Some(mut field) = multipart.next_field().await.map_err(|e| e.status())? {
        field_count += 1;
        if field_count > MAX_EMBY_WEBHOOK_MULTIPART_FIELDS {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
        let is_payload_field = field.name().is_some_and(|name| {
            name.eq_ignore_ascii_case("data") || name.eq_ignore_ascii_case("payload")
        });
        let is_image_name = field
            .name()
            .is_some_and(|name| name.eq_ignore_ascii_case("image"));
        let normalized_ct = normalize_uploaded_image_content_type(field.content_type());
        if is_payload_field {
            let bytes = read_bounded_multipart_field(
                &mut field,
                MAX_EMBY_WEBHOOK_JSON_BYTES,
                &mut total_read,
                false,
            )
            .await?
            .ok_or(StatusCode::PAYLOAD_TOO_LARGE)?;
            payload = Some(
                serde_json::from_slice::<serde_json::Value>(&bytes)
                    .map_err(|_| StatusCode::BAD_REQUEST)?,
            );
        } else if uploaded_image.is_none() && (is_image_name || normalized_ct.is_some()) {
            let maybe_bytes = read_bounded_multipart_field(
                &mut field,
                IntegrationDispatcher::MAX_EMBY_POSTER_BYTES,
                &mut total_read,
                true,
            )
            .await?;
            if let Some(bytes) = maybe_bytes.filter(|b| !b.is_empty()) {
                let ctype = normalized_ct.unwrap_or("image/jpeg");
                uploaded_image = Some((bytes, ctype));
            }
        } else {
            drain_bounded_multipart_field(&mut field, &mut total_read).await?;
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
    if !is_valid_webhook_server_id(&q.server_id) {
        return StatusCode::BAD_REQUEST;
    }

    let (payload, uploaded_image) = match extract_emby_webhook_payload(&st, req).await {
        Ok(extracted) => extracted,
        Err(status) => return status,
    };

    let outcome =
        handle_emby_inbound_webhook_service(&st, &cfg, payload, uploaded_image, &q.server_id).await;
    webhook_status(outcome)
}

#[cfg(test)]
mod webhook_hardening_tests {
    use super::*;
    use crate::api::build_router;
    use crate::api::test_support::build_test_api_state;
    use axum::body::Body;
    use tower::ServiceExt;

    #[test]
    fn webhook_server_id_validator_rejects_oversized_and_control_chars() {
        assert!(is_valid_webhook_server_id(""));
        assert!(is_valid_webhook_server_id("emby-primary-01"));
        assert!(!is_valid_webhook_server_id("emby\r\ninject"));
        assert!(!is_valid_webhook_server_id(
            &"s".repeat(MAX_EMBY_WEBHOOK_SERVER_ID_BYTES + 1)
        ));
    }

    #[tokio::test]
    async fn multipart_webhook_rejects_oversized_payload_too_many_fields_and_bad_server_id() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.emby_webhook.callback_secret = "mp-hardening-secret".into();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state.clone());

        let bad_sid = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/webhook/emby?token=mp-hardening-secret&server_id=bad%0Aid")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"Event":"system.ping"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad_sid.status(), StatusCode::BAD_REQUEST);

        let boundary = "----HardeningBoundary";
        let oversized_cl = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/webhook/emby?token=mp-hardening-secret")
                    .header(
                        header::CONTENT_TYPE,
                        format!("multipart/form-data; boundary={boundary}"),
                    )
                    .header(
                        header::CONTENT_LENGTH,
                        (MAX_EMBY_WEBHOOK_MULTIPART_TOTAL_BYTES + 1).to_string(),
                    )
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(oversized_cl.status(), StatusCode::PAYLOAD_TOO_LARGE);

        let mut many_fields = String::new();
        for i in 0..=MAX_EMBY_WEBHOOK_MULTIPART_FIELDS {
            many_fields.push_str(&format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"extra_{i}\"\r\n\r\nx\r\n"
            ));
        }
        many_fields.push_str(&format!("--{boundary}--\r\n"));
        let too_many_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/webhook/emby?token=mp-hardening-secret")
                    .header(
                        header::CONTENT_TYPE,
                        format!("multipart/form-data; boundary={boundary}"),
                    )
                    .body(Body::from(many_fields))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(too_many_resp.status(), StatusCode::PAYLOAD_TOO_LARGE);

        let oversized_json_part = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"payload\"\r\nContent-Type: application/json\r\n\r\n{}\r\n--{boundary}--\r\n",
            " ".repeat(MAX_EMBY_WEBHOOK_JSON_BYTES + 32)
        );
        let oversized_part_resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/webhook/emby?token=mp-hardening-secret")
                    .header(
                        header::CONTENT_TYPE,
                        format!("multipart/form-data; boundary={boundary}"),
                    )
                    .body(Body::from(oversized_json_part))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(oversized_part_resp.status(), StatusCode::PAYLOAD_TOO_LARGE);

        state.coord.shutdown_log_writer().await;
    }
}
