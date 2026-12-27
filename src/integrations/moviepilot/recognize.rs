use super::super::http::{
    circuit_breaker_target_key, drain_and_discard, outcome_for_body_error, parse_retry_after,
    read_bounded_json, send_measured_with_retry, validate_target_url, CancelSignal,
    IntegrationOutcome, IntegrationTarget, ResiliencePolicy, RetrySendError, MAX_DRAIN_BYTES,
};
use super::super::IntegrationDispatcher;
use super::cache::{
    get_moviepilot_recognize_lock, read_cached_moviepilot_recognize,
    write_cached_moviepilot_recognize, MoviePilotRecognizeKey, MOVIEPILOT_RECOGNIZE_CACHE_TTL,
    MOVIEPILOT_RECOGNIZE_NEGATIVE_CACHE_TTL,
};
use super::client::{normalized_base_url, redact_api_key, MOVIEPILOT_MAX_RESPONSE_BYTES};
use super::parse::{parse_recognize_payload, MoviePilotRecognizeFallback};
use crate::models::MoviePilotConfig;
use chrono::Utc;
use serde_json::Value;
use std::time::Duration;

const MAX_RECOGNIZE_TITLE_CHARS: usize = 512;

fn truncate_utf8_chars(raw: &str, max_chars: usize) -> &str {
    match raw.char_indices().nth(max_chars) {
        Some((byte_idx, _)) => &raw[..byte_idx],
        None => raw,
    }
}

pub(crate) async fn recognize_media_fallback(
    dispatcher: &IntegrationDispatcher,
    cfg: &MoviePilotConfig,
    title_or_filename: &str,
) -> Option<MoviePilotRecognizeFallback> {
    if !cfg.enabled || !cfg.enable_recognize_fallback {
        return None;
    }
    let query_title = truncate_utf8_chars(title_or_filename.trim(), MAX_RECOGNIZE_TITLE_CHARS);
    if query_title.is_empty() {
        return None;
    }
    let api_key = cfg.api_key.trim();
    if api_key.chars().any(|c| c.is_control()) {
        return None;
    }
    let base = normalized_base_url(&cfg.host).ok()?;
    let encoded = url::form_urlencoded::byte_serialize(query_title.as_bytes()).collect::<String>();
    let url = format!("{}/api/v1/media/recognize?title={}", base, encoded);
    if let Err(e) = validate_target_url(dispatcher, IntegrationTarget::MoviePilot, &url) {
        tracing::warn!(
            error = %e,
            "MoviePilot recognize fallback blocked by outbound policy"
        );
        return None;
    }

    let cache_key = MoviePilotRecognizeKey {
        base_url: base,
        query_title: query_title.to_string(),
    };
    if let Some(hit) = read_cached_moviepilot_recognize(dispatcher, &cache_key) {
        return hit;
    }

    let breaker_key = circuit_breaker_target_key(&cache_key.base_url);
    if dispatcher
        .circuit_breakers
        .is_open(IntegrationTarget::MoviePilot, &breaker_key)
        .is_some()
    {
        return None;
    }

    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);
    if cancel.is_cancelled() {
        return None;
    }

    let key_lock = get_moviepilot_recognize_lock(dispatcher, &cache_key);
    let _flight_guard = tokio::select! {
        biased;
        _ = cancel.cancelled() => return None,
        guard = key_lock.lock() => guard,
    };
    if let Some(hit) = read_cached_moviepilot_recognize(dispatcher, &cache_key) {
        return hit;
    }
    if dispatcher
        .circuit_breakers
        .is_open(IntegrationTarget::MoviePilot, &breaker_key)
        .is_some()
    {
        return None;
    }

    let _permit = tokio::select! {
        biased;
        _ = cancel.cancelled() => return None,
        permit = dispatcher.moviepilot_recognize_semaphore.acquire() => permit.ok()?,
    };

    let timeout = recognize_timeout(cfg.timeout_seconds);

    let (resp, mut pending_metric) = match send_measured_with_retry(
        dispatcher,
        IntegrationTarget::MoviePilot,
        &cache_key.base_url,
        ResiliencePolicy::moviepilot_fallback(),
        &mut cancel,
        || {
            let mut req = dispatcher
                .lan_client
                .get(&url)
                .header("Accept", "application/json")
                .timeout(timeout);
            if !api_key.is_empty() {
                req = req.header("X-API-KEY", api_key);
            }
            req
        },
    )
    .await
    {
        Ok((r, pending)) if r.status().is_success() => (r, pending),
        Ok((r, _)) => {
            let status = r.status();
            let neg_ttl = if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                parse_retry_after(r.headers(), Utc::now())
                    .map(|d| {
                        d.clamp(
                            MOVIEPILOT_RECOGNIZE_NEGATIVE_CACHE_TTL,
                            MOVIEPILOT_RECOGNIZE_CACHE_TTL,
                        )
                    })
                    .unwrap_or(MOVIEPILOT_RECOGNIZE_NEGATIVE_CACHE_TTL)
            } else {
                MOVIEPILOT_RECOGNIZE_NEGATIVE_CACHE_TTL
            };
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return None,
                _ = drain_and_discard(r, MAX_DRAIN_BYTES) => {}
            }
            tracing::warn!(
                status = status.as_u16(),
                "MoviePilot recognize fallback returned non-success status"
            );
            write_cached_moviepilot_recognize(dispatcher, cache_key, None, neg_ttl);
            return None;
        }
        Err(RetrySendError::Transport(e)) => {
            let safe_err = redact_api_key(&e.without_url().to_string(), api_key);
            tracing::warn!(
                error = %safe_err,
                "MoviePilot recognize fallback request failed, degrading gracefully"
            );
            write_cached_moviepilot_recognize(
                dispatcher,
                cache_key,
                None,
                MOVIEPILOT_RECOGNIZE_NEGATIVE_CACHE_TTL,
            );
            return None;
        }
        Err(RetrySendError::CircuitOpen { retry_after }) => {
            tracing::debug!(
                retry_after_secs = retry_after.as_secs().max(1),
                "MoviePilot recognize fallback skipped by open circuit breaker"
            );
            return None;
        }
        Err(RetrySendError::Cancelled) => return None,
    };

    if let Err(err) = dispatcher.validate_outbound_url(resp.url().as_str()) {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::PolicyBlocked);
        }
        tracing::warn!(
            error = %err,
            "MoviePilot recognize fallback final URL blocked by outbound policy after redirect"
        );
        return None;
    }
    let status = resp.status();
    let json_res = tokio::select! {
        biased;
        _ = cancel.cancelled() => return None,
        res = read_bounded_json::<Value>(resp, MOVIEPILOT_MAX_RESPONSE_BYTES) => res,
    };
    let json = match json_res {
        Ok(val) => val,
        Err(e) => {
            if let Some(m) = pending_metric.take() {
                m.record(outcome_for_body_error(&e));
            }
            let safe_err = redact_api_key(&e.to_string(), api_key);
            tracing::warn!(
                status = status.as_u16(),
                error = %safe_err,
                "MoviePilot recognize fallback returned invalid JSON"
            );
            write_cached_moviepilot_recognize(
                dispatcher,
                cache_key,
                None,
                MOVIEPILOT_RECOGNIZE_NEGATIVE_CACHE_TTL,
            );
            return None;
        }
    };
    if json.get("success").and_then(|v| v.as_bool()) == Some(false) {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        let reason = json
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");
        let safe_reason =
            crate::outbound::truncate_body_for_log(&redact_api_key(reason, api_key), 256);
        tracing::warn!(
            status = status.as_u16(),
            reason = %safe_reason,
            "MoviePilot recognize fallback API returned success=false"
        );
        write_cached_moviepilot_recognize(
            dispatcher,
            cache_key,
            None,
            MOVIEPILOT_RECOGNIZE_NEGATIVE_CACHE_TTL,
        );
        return None;
    }
    if let Some(m) = pending_metric.take() {
        m.record(IntegrationOutcome::Success);
    }
    let Some(parsed) = parse_recognize_payload(&json) else {
        write_cached_moviepilot_recognize(
            dispatcher,
            cache_key,
            None,
            MOVIEPILOT_RECOGNIZE_NEGATIVE_CACHE_TTL,
        );
        return None;
    };
    write_cached_moviepilot_recognize(
        dispatcher,
        cache_key,
        Some(parsed.clone()),
        MOVIEPILOT_RECOGNIZE_CACHE_TTL,
    );
    Some(parsed)
}

pub(super) fn recognize_timeout(timeout_seconds: u64) -> Duration {
    Duration::from_secs(timeout_seconds.clamp(1, 15))
}
