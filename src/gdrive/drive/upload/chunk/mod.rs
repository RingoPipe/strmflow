mod request;
mod response;
mod retry;

use self::request::format_chunk_content_range;
use self::response::{parse_completed_response, CompletedResponseParse};
use self::retry::{ChunkAttemptContext, RetryStepOutcome};
use super::session::ResumableUploadSession;
use super::RESUMABLE_CHUNK_MAX_RETRIES;
use crate::gdrive::drive::GdriveDriveClient;
use crate::models::CloudNode;
use anyhow::{bail, Result};

pub(super) enum ChunkSendOutcome {
    Completed(Box<CloudNode>),
    Progressed,
}

impl GdriveDriveClient<'_> {
    pub(super) async fn send_resumable_chunk(
        &self,
        session: &mut ResumableUploadSession<'_>,
        file: &mut tokio::fs::File,
        chunk_bytes: axum::body::Bytes,
    ) -> Result<ChunkSendOutcome> {
        let abort_ctx = session.abort_ctx();
        let filled = chunk_bytes.len();
        let content_range = format_chunk_content_range(session.offset, filled, session.total_size);
        let mut chunk_refreshed_auth = false;

        for chunk_attempt in 0..RESUMABLE_CHUNK_MAX_RETRIES {
            let send_res = self
                .send_chunk_put(session, &content_range, chunk_bytes.clone(), abort_ctx)
                .await?;

            let step = match send_res {
                Ok(resp) => {
                    let status = resp.status();
                    if status.as_u16() == 308 {
                        return self
                            .handle_incomplete_response(session, file, resp, filled)
                            .await;
                    }
                    if status.is_success() {
                        match parse_completed_response(
                            resp,
                            session.drive_id,
                            &content_range,
                            abort_ctx,
                        )
                        .await?
                        {
                            CompletedResponseParse::Completed(node) => {
                                return Ok(ChunkSendOutcome::Completed(node));
                            }
                            CompletedResponseParse::RetryableBodyError(body_err) => {
                                self.handle_completed_body_retry(
                                    session,
                                    file,
                                    chunk_attempt,
                                    body_err,
                                )
                                .await?
                            }
                        }
                    } else {
                        let attempt_ctx = ChunkAttemptContext {
                            content_range: &content_range,
                            attempt: chunk_attempt,
                            refreshed_auth: &mut chunk_refreshed_auth,
                        };
                        self.handle_error_response(session, file, resp, attempt_ctx)
                            .await?
                    }
                }
                Err(e) => {
                    self.handle_transport_error(session, file, e, &content_range, chunk_attempt)
                        .await?
                }
            };

            match step {
                RetryStepOutcome::Completed(node) => {
                    return Ok(ChunkSendOutcome::Completed(node));
                }
                RetryStepOutcome::Progressed => return Ok(ChunkSendOutcome::Progressed),
                RetryStepOutcome::Retry => continue,
            }
        }

        bail!("断点续传分片 ({}) 超过最大重试次数", content_range)
    }
}
