use super::super::{RetryJsonBody, RetryRequestSpec, RetryResponseMode};
use crate::gdrive::{ControlledJsonOutcome, HubInner, RequestAbortCtx};
use crate::models::GoogleAccount;
use anyhow::{bail, Result};
use reqwest::Method;

impl HubInner {
    /// Guarded PATCH helper with rate limiting, 401 refresh, and 429/5xx exponential backoff.
    /// Strictly refuses execution when `acc.read_only_lock` is enabled.
    pub(in crate::gdrive) async fn patch_json_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        match self
            .patch_json_with_retry_controlled(acc, url, query, body, None)
            .await?
        {
            ControlledJsonOutcome::Value(v) => Ok(v),
            ControlledJsonOutcome::Aborted(_) => {
                bail!("Google Drive PATCH 请求已中止（{}）", url)
            }
        }
    }

    pub(in crate::gdrive) async fn patch_json_with_retry_controlled(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        body: &serde_json::Value,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<ControlledJsonOutcome> {
        if acc.read_only_lock {
            bail!(
                "账号 '{}' 已开启只读保护，禁止向 Google Drive 写入或移动文件。请先在账号管理中关闭只读保护或换绑读写账号。",
                acc.name
            );
        }
        self.execute_json_request_with_retry(
            acc,
            RetryRequestSpec {
                method: Method::PATCH,
                url,
                query,
                json_body: RetryJsonBody::Static(body),
                max_attempts: 7,
                retry_transient: true,
                max_retry_delay: None,
                response_mode: RetryResponseMode::LenientJsonSuccess,
                exhaust_label: "Google Drive PATCH",
                abort_ctx,
            },
        )
        .await
    }

    pub(in crate::gdrive) async fn patch_json_generic_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        match self
            .patch_json_generic_with_retry_controlled(acc, url, query, body, None)
            .await?
        {
            ControlledJsonOutcome::Value(v) => Ok(v),
            ControlledJsonOutcome::Aborted(_) => {
                bail!("Google API PATCH 请求已中止（{}）", url)
            }
        }
    }

    pub(in crate::gdrive) async fn patch_json_generic_with_retry_controlled(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        body: &serde_json::Value,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<ControlledJsonOutcome> {
        self.ensure_drive_write_allowed(acc, url)?;
        self.execute_json_request_with_retry(
            acc,
            RetryRequestSpec {
                method: Method::PATCH,
                url,
                query,
                json_body: RetryJsonBody::Static(body),
                max_attempts: 6,
                retry_transient: true,
                max_retry_delay: None,
                response_mode: RetryResponseMode::LenientJsonSuccess,
                exhaust_label: "Google API PATCH",
                abort_ctx,
            },
        )
        .await
    }
}
