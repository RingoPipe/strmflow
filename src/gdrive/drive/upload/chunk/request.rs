use super::super::session::ResumableUploadSession;
use crate::gdrive::drive::GdriveDriveClient;
use crate::gdrive::RequestAbortCtx;
use anyhow::{bail, Result};

pub(super) fn format_chunk_content_range(offset: u64, filled: usize, total_size: u64) -> String {
    let end = offset + filled as u64 - 1;
    format!("bytes {}-{}/{}", offset, end, total_size)
}

impl GdriveDriveClient<'_> {
    pub(super) async fn send_chunk_put(
        &self,
        session: &ResumableUploadSession<'_>,
        content_range: &str,
        chunk_bytes: axum::body::Bytes,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<std::result::Result<reqwest::Response, reqwest::Error>> {
        if abort_ctx.and_then(|ctx| ctx.check_aborted()).is_some() {
            bail!("任务已取消");
        }
        if self
            .inner
            .acquire_rate_slot_for_controlled(session.acc, abort_ctx)
            .await
            .is_err()
        {
            bail!("任务已取消");
        }
        let req_fut = session
            .client
            .put(&session.session_uri)
            .bearer_auth(&session.token)
            .header("Content-Type", &session.mime)
            .header("Content-Range", content_range)
            .body(chunk_bytes)
            .send();
        let send_res = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
            tokio::select! {
                biased;
                _ = ctx.wait_aborted() => bail!("任务已取消"),
                r = req_fut => r,
            }
        } else {
            req_fut.await
        };
        Ok(send_res)
    }
}
