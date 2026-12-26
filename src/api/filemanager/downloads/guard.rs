use super::super::ArchiveTokenStore;
use crate::api::{err_resp, ApiState};
use crate::filemanager;
use axum::{
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::sync::Arc;
use tokio::sync::OwnedSemaphorePermit;

const ARCHIVE_RETRY_AFTER_SECS: u64 = 5;
const MAX_ARCHIVE_TOKEN_BYTES: usize = 128;

fn is_valid_archive_token(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= MAX_ARCHIVE_TOKEN_BYTES
        && !token.chars().any(char::is_control)
}

pub(super) fn archive_shutting_down_response() -> Response {
    err_resp(
        StatusCode::SERVICE_UNAVAILABLE,
        "服务正在关闭，暂不接受新的归档下载",
    )
    .into_response()
}

fn archive_token_invalid_response() -> Response {
    err_resp(
        StatusCode::NOT_FOUND,
        "下载链接已失效或已使用，请重新发起打包",
    )
    .into_response()
}

fn archive_rate_limited_response(retry_after_secs: u64) -> Response {
    let retry_after = retry_after_secs.max(1);
    let mut resp = (
        StatusCode::TOO_MANY_REQUESTS,
        Json(json!({
            "error": "并发归档下载任务已达上限，请稍后重试",
            "retry_after_seconds": retry_after
        })),
    )
        .into_response();
    if let Ok(val) = HeaderValue::from_str(&retry_after.to_string()) {
        resp.headers_mut().insert(header::RETRY_AFTER, val);
    }
    resp
}

pub(super) fn acquire_archive_download(
    st: &ApiState,
    archive_tokens: &ArchiveTokenStore,
    token: &str,
    head_only: bool,
) -> Result<
    (
        Arc<filemanager::PreparedArchivePlan>,
        Option<OwnedSemaphorePermit>,
    ),
    Box<Response>,
> {
    if st.is_shutting_down() {
        return Err(Box::new(archive_shutting_down_response()));
    }
    if !is_valid_archive_token(token) {
        return Err(Box::new(archive_token_invalid_response()));
    }
    if head_only {
        let Some(plan) = archive_tokens.get(token) else {
            return Err(Box::new(archive_token_invalid_response()));
        };
        return Ok((plan, None));
    }
    if archive_tokens.get(token).is_none() {
        return Err(Box::new(archive_token_invalid_response()));
    }
    let Ok(permit) = Arc::clone(&st.archive_download_semaphore).try_acquire_owned() else {
        return Err(Box::new(archive_rate_limited_response(
            ARCHIVE_RETRY_AFTER_SECS,
        )));
    };
    let Some(plan) = archive_tokens.acquire_for_stream(token) else {
        return Err(Box::new(archive_token_invalid_response()));
    };
    Ok((plan, Some(permit)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_token_validator_rejects_empty_oversized_and_control_tokens() {
        assert!(!is_valid_archive_token(""));
        assert!(!is_valid_archive_token(
            &"a".repeat(MAX_ARCHIVE_TOKEN_BYTES + 1)
        ));
        assert!(!is_valid_archive_token("tok\r\n123"));
        assert!(is_valid_archive_token("0123456789abcdef0123456789abcdef"));
    }
}
