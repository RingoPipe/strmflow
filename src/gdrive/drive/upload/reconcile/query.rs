use super::super::session::ResumableUploadSession;
use super::types::ResumableQueryOutcome;
use crate::gdrive::drive::GdriveDriveClient;

impl GdriveDriveClient<'_> {
    pub(super) async fn query_resumable_upload_offset(
        &self,
        session: &ResumableUploadSession<'_>,
    ) -> ResumableQueryOutcome {
        let abort_ctx = session.abort_ctx();
        if abort_ctx.and_then(|ctx| ctx.check_aborted()).is_some() {
            return ResumableQueryOutcome::Aborted;
        }
        if self
            .inner
            .acquire_rate_slot_for_controlled(session.acc, abort_ctx)
            .await
            .is_err()
        {
            return ResumableQueryOutcome::Aborted;
        }
        let req_fut = session
            .client
            .put(&session.session_uri)
            .bearer_auth(&session.token)
            .header("Content-Length", "0")
            .header("Content-Range", format!("bytes */{}", session.total_size))
            .body(Vec::<u8>::new())
            .send();
        let send_res = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
            tokio::select! {
                biased;
                _ = ctx.wait_aborted() => return ResumableQueryOutcome::Aborted,
                r = req_fut => r,
            }
        } else {
            req_fut.await
        };
        let resp = match send_res {
            Ok(r) => r,
            Err(_) => return ResumableQueryOutcome::TransientError,
        };
        self.classify_resumable_query_response(session, resp, abort_ctx)
            .await
    }
}
