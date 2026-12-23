use crate::gdrive::drive::GdriveDriveClient;
use crate::gdrive::{ControlledTokenOutcome, RequestAbortCtx};
use crate::models::GoogleAccount;
use anyhow::{bail, Result};

impl GdriveDriveClient<'_> {
    pub(super) async fn send_stream_download_request(
        &self,
        client: &reqwest::Client,
        acc: &GoogleAccount,
        url: &str,
        range_header: Option<&str>,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<std::result::Result<reqwest::Response, reqwest::Error>> {
        if abort_ctx.and_then(|ctx| ctx.check_aborted()).is_some() {
            bail!("任务已取消");
        }
        if self
            .inner
            .acquire_rate_slot_for_controlled(acc, abort_ctx)
            .await
            .is_err()
        {
            bail!("任务已取消");
        }
        let token = match self
            .inner
            .auth()
            .get_access_token_controlled(acc, false, abort_ctx)
            .await?
        {
            ControlledTokenOutcome::Token(tok) => tok,
            ControlledTokenOutcome::Aborted(_) => bail!("任务已取消"),
        };
        let mut req = client
            .get(url)
            .bearer_auth(&token)
            .query(&[("alt", "media"), ("supportsAllDrives", "true")]);
        if let Some(r) = range_header.map(str::trim).filter(|s| !s.is_empty()) {
            req = req.header(reqwest::header::RANGE, r);
        }
        let req_fut = req.send();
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
