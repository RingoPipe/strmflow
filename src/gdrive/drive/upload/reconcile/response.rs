use super::super::session::{parse_resumable_range_next_offset, ResumableUploadSession};
use super::types::ResumableQueryOutcome;
use crate::gdrive::abort::RequestAbortCtx;
use crate::gdrive::drive::{is_retryable_transfer_status, parse_file_json, GdriveDriveClient};
use crate::gdrive::http::{
    drain_and_discard_response, read_bounded_bytes, read_bounded_error_text, BoundedBodyError,
    MAX_GDRIVE_DRAIN_BYTES, MAX_GDRIVE_ERROR_BODY_BYTES, MAX_GDRIVE_JSON_RESPONSE_BYTES,
};

impl GdriveDriveClient<'_> {
    pub(super) async fn classify_resumable_query_response(
        &self,
        session: &ResumableUploadSession<'_>,
        resp: reqwest::Response,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> ResumableQueryOutcome {
        let status = resp.status();
        if status.as_u16() == 308 {
            let committed = resp
                .headers()
                .get(reqwest::header::RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_resumable_range_next_offset)
                .unwrap_or(0)
                .min(session.total_size);
            if drain_and_discard_response(resp, MAX_GDRIVE_DRAIN_BYTES, abort_ctx)
                .await
                .is_err()
            {
                return ResumableQueryOutcome::Aborted;
            }
            return ResumableQueryOutcome::CommittedOffset(committed);
        }
        if status.is_success() {
            match read_bounded_bytes(resp, MAX_GDRIVE_JSON_RESPONSE_BYTES, abort_ctx).await {
                Ok(bytes) => {
                    if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                        if let Some(node) = parse_file_json(&val, session.drive_id) {
                            return ResumableQueryOutcome::Completed(node);
                        }
                    }
                    return ResumableQueryOutcome::TransientError;
                }
                Err(BoundedBodyError::Aborted(_)) => return ResumableQueryOutcome::Aborted,
                Err(_) => return ResumableQueryOutcome::TransientError,
            }
        }
        if status == reqwest::StatusCode::UNAUTHORIZED {
            if drain_and_discard_response(resp, MAX_GDRIVE_DRAIN_BYTES, abort_ctx)
                .await
                .is_err()
            {
                return ResumableQueryOutcome::Aborted;
            }
            return ResumableQueryOutcome::Unauthorized;
        }
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            let retry_after = self.inner.parse_retry_after_headers(resp.headers());
            if drain_and_discard_response(resp, MAX_GDRIVE_DRAIN_BYTES, abort_ctx)
                .await
                .is_err()
            {
                return ResumableQueryOutcome::Aborted;
            }
            if let Some(ra) = retry_after {
                self.inner.apply_retry_after_cooldown(&session.acc.id, ra);
            }
            return ResumableQueryOutcome::RateLimited {
                retry_after,
                reason: "429",
            };
        }
        if status == reqwest::StatusCode::FORBIDDEN {
            let retry_after = self.inner.parse_retry_after_headers(resp.headers());
            let txt =
                match read_bounded_error_text(resp, MAX_GDRIVE_ERROR_BODY_BYTES, abort_ctx).await {
                    Ok(t) => t,
                    Err(_) => return ResumableQueryOutcome::Aborted,
                };
            if is_retryable_transfer_status(status, &txt) {
                if let Some(ra) = retry_after {
                    self.inner.apply_retry_after_cooldown(&session.acc.id, ra);
                }
                return ResumableQueryOutcome::RateLimited {
                    retry_after,
                    reason: "403_rate_limit",
                };
            }
            return ResumableQueryOutcome::TransientError;
        }
        if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::GONE {
            let txt =
                match read_bounded_error_text(resp, MAX_GDRIVE_ERROR_BODY_BYTES, abort_ctx).await {
                    Ok(t) => t,
                    Err(_) => return ResumableQueryOutcome::Aborted,
                };
            return ResumableQueryOutcome::SessionGone(format!(
                "断点续传会话已过期或不存在 ({})：{}",
                status, txt
            ));
        }
        if drain_and_discard_response(resp, MAX_GDRIVE_DRAIN_BYTES, abort_ctx)
            .await
            .is_err()
        {
            return ResumableQueryOutcome::Aborted;
        }
        ResumableQueryOutcome::TransientError
    }
}
