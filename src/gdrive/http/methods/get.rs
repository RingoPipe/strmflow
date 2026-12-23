use super::super::{RetryJsonBody, RetryRequestSpec, RetryResponseMode};
use crate::gdrive::{ControlledJsonOutcome, HubInner, RequestAbortCtx};
use crate::models::GoogleAccount;
use anyhow::{bail, Result};
use reqwest::Method;

impl HubInner {
    pub(in crate::gdrive) async fn get_json_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
    ) -> Result<serde_json::Value> {
        match self
            .get_json_with_retry_controlled(acc, url, query, None)
            .await?
        {
            ControlledJsonOutcome::Value(v) => Ok(v),
            ControlledJsonOutcome::Aborted(_) => bail!("Google API 请求已中止（{}）", url),
        }
    }

    pub(in crate::gdrive) async fn get_json_with_retry_controlled(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<ControlledJsonOutcome> {
        self.execute_json_request_with_retry(
            acc,
            RetryRequestSpec {
                method: Method::GET,
                url,
                query,
                json_body: RetryJsonBody::None,
                max_attempts: 7,
                retry_transient: true,
                max_retry_delay: None,
                response_mode: RetryResponseMode::StrictJsonOk,
                exhaust_label: "Google API",
                abort_ctx,
            },
        )
        .await
    }
}
