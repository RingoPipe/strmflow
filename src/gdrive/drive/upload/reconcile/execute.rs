use super::super::session::ResumableUploadSession;
use super::super::RESUMABLE_MAX_STALL_RETRIES;
use super::types::{ReconcileOutcome, ResumableQueryOutcome};
use crate::gdrive::drive::GdriveDriveClient;
use crate::gdrive::http::compute_rate_limit_delay;
use crate::gdrive::ControlledTokenOutcome;
use anyhow::{bail, Context, Result};
use std::io::SeekFrom;
use tokio::io::AsyncSeekExt;

async fn apply_committed_offset(
    session: &mut ResumableUploadSession<'_>,
    file: &mut tokio::fs::File,
    committed: u64,
) -> Result<ReconcileOutcome> {
    if committed > session.offset {
        session.stall_count = 0;
        file.seek(SeekFrom::Start(committed)).await?;
        session.offset = committed;
        Ok(ReconcileOutcome::Adjusted)
    } else if committed < session.offset {
        session.stall_count += 1;
        if session.stall_count > RESUMABLE_MAX_STALL_RETRIES {
            bail!(
                "断点续传在偏移 {}/{} 处停滞（服务端回退至 {}）",
                session.offset,
                session.total_size,
                committed
            );
        }
        file.seek(SeekFrom::Start(committed)).await?;
        session.offset = committed;
        Ok(ReconcileOutcome::Adjusted)
    } else {
        Ok(ReconcileOutcome::RetrySameChunk)
    }
}

impl GdriveDriveClient<'_> {
    pub(in crate::gdrive::drive::upload) async fn reconcile_resumable_offset(
        &self,
        session: &mut ResumableUploadSession<'_>,
        file: &mut tokio::fs::File,
    ) -> Result<ReconcileOutcome> {
        let abort_ctx = session.abort_ctx();
        let mut refreshed_auth = false;
        loop {
            match self.query_resumable_upload_offset(session).await {
                ResumableQueryOutcome::Completed(node) => {
                    return Ok(ReconcileOutcome::Completed(Box::new(node)));
                }
                ResumableQueryOutcome::CommittedOffset(committed) => {
                    return apply_committed_offset(session, file, committed).await;
                }
                ResumableQueryOutcome::SessionGone(msg) => bail!("{}", msg),
                ResumableQueryOutcome::Unauthorized => {
                    if !refreshed_auth {
                        refreshed_auth = true;
                        crate::metrics::record_gdrive_retry("PUT", "401");
                        session.token = match self
                            .inner
                            .auth()
                            .get_access_token_controlled(session.acc, true, abort_ctx)
                            .await
                            .context("断点续传查询偏移量时刷新 OAuth 令牌失败")?
                        {
                            ControlledTokenOutcome::Token(tok) => tok,
                            ControlledTokenOutcome::Aborted(_) => bail!("任务已取消"),
                        };
                        continue;
                    }
                    return Ok(ReconcileOutcome::RetrySameChunk);
                }
                ResumableQueryOutcome::RateLimited {
                    retry_after,
                    reason,
                } => {
                    crate::metrics::record_gdrive_retry("PUT", reason);
                    let local_dur = self.transfer_backoff_duration(0);
                    let dur = compute_rate_limit_delay(local_dur, retry_after);
                    if self
                        .inner
                        .sleep_retry_backoff(dur, abort_ctx)
                        .await
                        .is_some()
                    {
                        bail!("任务已取消");
                    }
                    return Ok(ReconcileOutcome::RetrySameChunk);
                }
                ResumableQueryOutcome::TransientError => {
                    return Ok(ReconcileOutcome::RetrySameChunk);
                }
                ResumableQueryOutcome::Aborted => bail!("任务已取消"),
            }
        }
    }
}
