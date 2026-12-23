use super::super::{RetryJsonBody, RetryRequestSpec, RetryResponseMode};
use crate::gdrive::{ControlledJsonOutcome, HubInner, RequestAbortCtx};
use crate::models::GoogleAccount;
use anyhow::{bail, Result};
use reqwest::Method;

impl HubInner {
    pub(in crate::gdrive) async fn delete_generic_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
    ) -> Result<()> {
        match self
            .delete_generic_with_retry_controlled(acc, url, query, None)
            .await?
        {
            ControlledJsonOutcome::Value(_) => Ok(()),
            ControlledJsonOutcome::Aborted(_) => {
                bail!("Google API DELETE 请求已中止（{}）", url)
            }
        }
    }

    pub(in crate::gdrive) async fn delete_generic_with_retry_controlled(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<ControlledJsonOutcome> {
        self.ensure_drive_write_allowed(acc, url)?;
        self.execute_json_request_with_retry(
            acc,
            RetryRequestSpec {
                method: Method::DELETE,
                url,
                query,
                json_body: RetryJsonBody::None,
                max_attempts: 6,
                retry_transient: true,
                max_retry_delay: None,
                response_mode: RetryResponseMode::EmptyOrNotFoundSuccess,
                exhaust_label: "Google API DELETE",
                abort_ctx,
            },
        )
        .await
    }
}
