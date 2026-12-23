use super::super::reconcile::ReconcileOutcome;
use super::super::session::ResumableUploadSession;
use super::super::RESUMABLE_CHUNK_MAX_RETRIES;
use crate::gdrive::drive::{is_retryable_transfer_status, GdriveDriveClient};
use crate::gdrive::http::{
    compute_rate_limit_delay, read_bounded_error_text, MAX_GDRIVE_ERROR_BODY_BYTES,
};
use crate::gdrive::ControlledTokenOutcome;
use crate::models::CloudNode;
use anyhow::{bail, Result};

pub(super) enum RetryStepOutcome {
    Completed(Box<CloudNode>),
    Progressed,
    Retry,
}

pub(super) struct ChunkAttemptContext<'a> {
    pub(super) content_range: &'a str,
    pub(super) attempt: u32,
    pub(super) refreshed_auth: &'a mut bool,
}

impl GdriveDriveClient<'_> {
    async fn reconcile_after_failure(
        &self,
        session: &mut ResumableUploadSession<'_>,
        file: &mut tokio::fs::File,
    ) -> Result<RetryStepOutcome> {
        match self.reconcile_resumable_offset(session, file).await? {
            ReconcileOutcome::Completed(node) => Ok(RetryStepOutcome::Completed(node)),
            ReconcileOutcome::Adjusted => Ok(RetryStepOutcome::Progressed),
            ReconcileOutcome::RetrySameChunk => Ok(RetryStepOutcome::Retry),
        }
    }

    pub(super) async fn handle_completed_body_retry(
        &self,
        session: &mut ResumableUploadSession<'_>,
        file: &mut tokio::fs::File,
        chunk_attempt: u32,
        body_err: anyhow::Error,
    ) -> Result<RetryStepOutcome> {
        let abort_ctx = session.abort_ctx();
        crate::metrics::record_gdrive_retry("PUT", "network");
        if chunk_attempt + 1 < RESUMABLE_CHUNK_MAX_RETRIES
            && self
                .inner
                .sleep_retry_backoff(self.transfer_backoff_duration(chunk_attempt), abort_ctx)
                .await
                .is_some()
        {
            bail!("任务已取消");
        }
        match self.reconcile_after_failure(session, file).await? {
            RetryStepOutcome::Retry if chunk_attempt + 1 >= RESUMABLE_CHUNK_MAX_RETRIES => {
                Err(body_err)
            }
            outcome => Ok(outcome),
        }
    }

    pub(super) async fn handle_error_response(
        &self,
        session: &mut ResumableUploadSession<'_>,
        file: &mut tokio::fs::File,
        resp: reqwest::Response,
        attempt_ctx: ChunkAttemptContext<'_>,
    ) -> Result<RetryStepOutcome> {
        let abort_ctx = session.abort_ctx();
        let status = resp.status();
        let retry_after = self.inner.parse_retry_after_headers(resp.headers());
        let txt = match read_bounded_error_text(resp, MAX_GDRIVE_ERROR_BODY_BYTES, abort_ctx).await
        {
            Ok(t) => t,
            Err(_) => bail!("任务已取消"),
        };

        if status == reqwest::StatusCode::UNAUTHORIZED
            && !*attempt_ctx.refreshed_auth
            && attempt_ctx.attempt + 1 < RESUMABLE_CHUNK_MAX_RETRIES
        {
            *attempt_ctx.refreshed_auth = true;
            crate::metrics::record_gdrive_retry("PUT", "401");
            session.token = match self
                .inner
                .auth()
                .get_access_token_controlled(session.acc, true, abort_ctx)
                .await?
            {
                ControlledTokenOutcome::Token(tok) => tok,
                ControlledTokenOutcome::Aborted(_) => bail!("任务已取消"),
            };
            return Ok(RetryStepOutcome::Retry);
        }

        let is_retryable = is_retryable_transfer_status(status, &txt);
        if is_retryable
            && (status == reqwest::StatusCode::TOO_MANY_REQUESTS
                || status == reqwest::StatusCode::FORBIDDEN)
        {
            if let Some(ra) = retry_after {
                self.inner.apply_retry_after_cooldown(&session.acc.id, ra);
            }
        }
        if is_retryable && attempt_ctx.attempt + 1 < RESUMABLE_CHUNK_MAX_RETRIES {
            let reason = if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                "429"
            } else if status == reqwest::StatusCode::FORBIDDEN {
                "403_rate_limit"
            } else {
                "5xx"
            };
            crate::metrics::record_gdrive_retry("PUT", reason);
            let local_dur = self.transfer_backoff_duration(attempt_ctx.attempt);
            let dur = compute_rate_limit_delay(local_dur, retry_after);
            if self
                .inner
                .sleep_retry_backoff(dur, abort_ctx)
                .await
                .is_some()
            {
                bail!("任务已取消");
            }
            if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                return Ok(RetryStepOutcome::Retry);
            }
            return self.reconcile_after_failure(session, file).await;
        }

        bail!(
            "断点续传分片 ({}) 失败 ({})：{}",
            attempt_ctx.content_range,
            status,
            txt
        );
    }

    pub(super) async fn handle_transport_error(
        &self,
        session: &mut ResumableUploadSession<'_>,
        file: &mut tokio::fs::File,
        err: reqwest::Error,
        content_range: &str,
        chunk_attempt: u32,
    ) -> Result<RetryStepOutcome> {
        if chunk_attempt + 1 >= RESUMABLE_CHUNK_MAX_RETRIES {
            return Err(anyhow::Error::new(err)
                .context(format!("断点续传分片 ({}) 发生网络错误", content_range)));
        }
        crate::metrics::record_gdrive_retry("PUT", "network");
        if self
            .inner
            .sleep_retry_backoff(
                self.transfer_backoff_duration(chunk_attempt),
                session.abort_ctx(),
            )
            .await
            .is_some()
        {
            bail!("任务已取消");
        }
        self.reconcile_after_failure(session, file).await
    }
}
