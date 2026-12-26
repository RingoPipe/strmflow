use super::MAX_GD_WEBHOOK_BODY_BYTES;
use crate::api::services::webhooks::{handle_gd_webhook_service, GdWebhookInput};
use crate::api::{webhook_status, ApiState};
use crate::models::constant_time_eq;
use axum::{
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

pub const WEBHOOK_CONFIG_GRACE_WINDOW: Duration = Duration::from_secs(5 * 60);
pub const WEBHOOK_AUTH_REJECT_LOG_INTERVAL: Duration = Duration::from_secs(60);
pub(crate) const WEBHOOK_LOG_CHANNEL_ID_MAX_CHARS: usize = 64;
const MAX_WEBHOOK_RESOURCE_STATE_BYTES: usize = 64;
const MAX_WEBHOOK_CHANNEL_ID_BYTES: usize = 256;
const MAX_WEBHOOK_CHANNEL_TOKEN_BYTES: usize = 512;

#[derive(Debug, Clone)]
struct WebhookGraceEntry {
    value: String,
    expires_at: std::time::Instant,
}

#[derive(Default)]
pub struct WebhookGraceState {
    previous_secret: Option<WebhookGraceEntry>,
    previous_path: Option<WebhookGraceEntry>,
    last_auth_reject_log_at: Option<std::time::Instant>,
    suppressed_auth_rejects: u64,
}

impl std::fmt::Debug for WebhookGraceState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebhookGraceState")
            .field(
                "previous_secret",
                &self.previous_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .field("previous_path", &self.previous_path)
            .field("last_auth_reject_log_at", &self.last_auth_reject_log_at)
            .field("suppressed_auth_rejects", &self.suppressed_auth_rejects)
            .finish()
    }
}

pub(crate) fn clamp_log_field(value: &str, max_chars: usize) -> String {
    let mut chars = value.chars().map(|c| if c.is_control() { ' ' } else { c });
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}...", prefix)
    } else {
        prefix
    }
}

impl WebhookGraceState {
    pub fn record_config_change(
        &mut self,
        prev_path: Option<String>,
        prev_secret: Option<String>,
        ttl: Duration,
    ) {
        self.record_config_change_at(prev_path, prev_secret, std::time::Instant::now(), ttl);
    }

    pub fn record_config_change_at(
        &mut self,
        prev_path: Option<String>,
        prev_secret: Option<String>,
        now: std::time::Instant,
        ttl: Duration,
    ) {
        if ttl.is_zero() {
            return;
        }
        let Some(expires_at) = now.checked_add(ttl) else {
            return;
        };
        if let Some(path) = prev_path {
            let trimmed = path.trim();
            if !trimmed.is_empty() {
                self.previous_path = Some(WebhookGraceEntry {
                    value: trimmed.to_string(),
                    expires_at,
                });
            }
        }
        if let Some(secret) = prev_secret {
            let trimmed = secret.trim();
            if !trimmed.is_empty() {
                self.previous_secret = Some(WebhookGraceEntry {
                    value: trimmed.to_string(),
                    expires_at,
                });
            }
        }
    }

    pub fn prune_expired_at(&mut self, now: std::time::Instant) {
        if self
            .previous_path
            .as_ref()
            .is_some_and(|entry| now >= entry.expires_at)
        {
            self.previous_path = None;
        }
        if self
            .previous_secret
            .as_ref()
            .is_some_and(|entry| now >= entry.expires_at)
        {
            self.previous_secret = None;
        }
    }

    pub fn matches_grace_path(&mut self, path: &str) -> bool {
        self.matches_grace_path_at(path, std::time::Instant::now())
    }

    pub fn matches_grace_path_at(&mut self, path: &str, now: std::time::Instant) -> bool {
        self.prune_expired_at(now);
        self.previous_path
            .as_ref()
            .is_some_and(|entry| entry.value == path)
    }

    pub fn matches_grace_secret(&mut self, token: &str) -> bool {
        self.matches_grace_secret_at(token, std::time::Instant::now())
    }

    pub fn matches_grace_secret_at(&mut self, token: &str, now: std::time::Instant) -> bool {
        self.prune_expired_at(now);
        if token.trim().is_empty() {
            return false;
        }
        self.previous_secret
            .as_ref()
            .is_some_and(|entry| constant_time_eq(token.as_bytes(), entry.value.as_bytes()))
    }

    pub fn should_log_auth_reject(&mut self) -> Option<u64> {
        self.should_log_auth_reject_at(std::time::Instant::now(), WEBHOOK_AUTH_REJECT_LOG_INTERVAL)
    }

    pub fn should_log_auth_reject_at(
        &mut self,
        now: std::time::Instant,
        min_interval: Duration,
    ) -> Option<u64> {
        match self.last_auth_reject_log_at {
            Some(last) if now.saturating_duration_since(last) < min_interval => {
                self.suppressed_auth_rejects = self.suppressed_auth_rejects.saturating_add(1);
                None
            }
            _ => {
                let suppressed = self.suppressed_auth_rejects;
                self.suppressed_auth_rejects = 0;
                self.last_auth_reject_log_at = Some(now);
                Some(suppressed)
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct DriveDebounceState {
    pub first_seen: Instant,
    pub last_seen: Instant,
    pub dirty: bool,
    pub worker_active: bool,
}

pub(crate) struct DebounceWorkerGuard {
    webhook_debouncer: Arc<Mutex<HashMap<String, DriveDebounceState>>>,
    drive_id: String,
    armed: bool,
}

impl DebounceWorkerGuard {
    pub(crate) fn new(
        webhook_debouncer: Arc<Mutex<HashMap<String, DriveDebounceState>>>,
        drive_id: String,
    ) -> Self {
        Self {
            webhook_debouncer,
            drive_id,
            armed: true,
        }
    }

    pub(crate) fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for DebounceWorkerGuard {
    fn drop(&mut self) {
        if self.armed {
            self.webhook_debouncer.lock().remove(&self.drive_id);
        }
    }
}

fn extract_bounded_header<'a>(
    headers: &'a HeaderMap,
    name: &str,
    max_bytes: usize,
) -> Result<&'a str, StatusCode> {
    let Some(raw) = headers.get(name) else {
        return Ok("");
    };
    if raw.as_bytes().len() > max_bytes {
        return Err(StatusCode::BAD_REQUEST);
    }
    let val = raw.to_str().map_err(|_| StatusCode::BAD_REQUEST)?;
    if val.chars().any(char::is_control) {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(val)
}

pub(crate) async fn handle_gd_webhook(
    State(st): State<ApiState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if let Some(cl_val) = headers.get(header::CONTENT_LENGTH) {
        let Ok(cl_str) = cl_val.to_str() else {
            return StatusCode::BAD_REQUEST;
        };
        let Ok(content_len) = cl_str.trim().parse::<usize>() else {
            return StatusCode::BAD_REQUEST;
        };
        if content_len > MAX_GD_WEBHOOK_BODY_BYTES {
            return StatusCode::PAYLOAD_TOO_LARGE;
        }
    }

    let resource_state = match extract_bounded_header(
        &headers,
        "x-goog-resource-state",
        MAX_WEBHOOK_RESOURCE_STATE_BYTES,
    ) {
        Ok(v) => v,
        Err(status) => return status,
    };
    let channel_id =
        match extract_bounded_header(&headers, "x-goog-channel-id", MAX_WEBHOOK_CHANNEL_ID_BYTES) {
            Ok(v) => v.to_string(),
            Err(status) => return status,
        };
    let channel_token = match extract_bounded_header(
        &headers,
        "x-goog-channel-token",
        MAX_WEBHOOK_CHANNEL_TOKEN_BYTES,
    ) {
        Ok(v) => v,
        Err(_) => return StatusCode::FORBIDDEN,
    };

    let outcome = handle_gd_webhook_service(
        &st,
        GdWebhookInput {
            resource_state,
            channel_id,
            channel_token,
        },
    )
    .await;
    webhook_status(outcome)
}
