use super::super::session::ResumableUploadSession;
use crate::gdrive::drive::GdriveDriveClient;
use crate::gdrive::RequestAbortCtx;
use anyhow::{bail, Result};

pub(super) fn format_chunk_content_range(offset: u64, filled: usize, total_size: u64) -> String {
    let end = offset.saturating_add((filled as u64).saturating_sub(1));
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

#[cfg(test)]
mod tests {
    use super::format_chunk_content_range;

    #[test]
    fn test_format_chunk_content_range_boundaries() {
        assert_eq!(format_chunk_content_range(0, 1, 1), "bytes 0-0/1");
        assert_eq!(
            format_chunk_content_range(0, 8 * 1024 * 1024, 20 * 1024 * 1024),
            "bytes 0-8388607/20971520"
        );
        assert_eq!(
            format_chunk_content_range(8 * 1024 * 1024, 512, 8 * 1024 * 1024 + 512),
            "bytes 8388608-8389119/8389120"
        );
        assert_eq!(format_chunk_content_range(0, 0, 10), "bytes 0-0/10");
        assert_eq!(
            format_chunk_content_range(u64::MAX, 4, u64::MAX),
            format!("bytes {}-{}/{}", u64::MAX, u64::MAX, u64::MAX)
        );
    }
}
