use super::{RetryJsonBody, RetryRequestSpec, RetryResponseMode};
use crate::gdrive::{ControlledJsonOutcome, HubInner, RequestAbortCtx};
use crate::models::GoogleAccount;
use anyhow::{bail, Result};
use reqwest::Method;
use std::time::Duration;

pub(in crate::gdrive) struct UnrestrictedPostOptions<'a> {
    pub max_attempts: u32,
    pub retry_transient: bool,
    pub max_retry_delay: Option<Duration>,
    pub response_mode: RetryResponseMode,
    pub exhaust_label: &'a str,
    pub abort_ctx: Option<RequestAbortCtx<'a>>,
}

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

    fn ensure_drive_write_allowed(&self, acc: &GoogleAccount, url: &str) -> Result<()> {
        // Drive read-only lock only guards Google Drive write endpoints; never block GCP IAM or Org Group APIs.
        if acc.read_only_lock && url.starts_with(&self.api_url("/drive/")) {
            bail!(
                "账号 '{}' 已开启只读保护，禁止向 Google Drive 写入或修改权限。请先在账号管理中关闭只读保护或换绑读写账号。",
                acc.name
            );
        }
        Ok(())
    }

    /// Read-lock-exempt POST helper for non-mutating Drive endpoints such as watch subscriptions
    /// (`/drive/v3/changes/watch` and `/drive/v3/channels/stop`).
    pub(in crate::gdrive) async fn post_json_unrestricted_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        json_body: RetryJsonBody<'_>,
        opts: UnrestrictedPostOptions<'_>,
    ) -> Result<serde_json::Value> {
        let exhaust_label = opts.exhaust_label;
        match self
            .execute_json_request_with_retry(
                acc,
                RetryRequestSpec {
                    method: Method::POST,
                    url,
                    query,
                    json_body,
                    max_attempts: opts.max_attempts,
                    retry_transient: opts.retry_transient,
                    max_retry_delay: opts.max_retry_delay,
                    response_mode: opts.response_mode,
                    exhaust_label,
                    abort_ctx: opts.abort_ctx,
                },
            )
            .await?
        {
            ControlledJsonOutcome::Value(v) => Ok(v),
            ControlledJsonOutcome::Aborted(_) => {
                bail!("{} 请求已中止（{}）", exhaust_label, url)
            }
        }
    }

    /// Guarded POST helper with rate limiting, 401 refresh, and 429/5xx exponential backoff.
    pub(in crate::gdrive) async fn post_json_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        match self
            .post_json_with_retry_controlled(acc, url, query, body, None)
            .await?
        {
            ControlledJsonOutcome::Value(v) => Ok(v),
            ControlledJsonOutcome::Aborted(_) => {
                bail!("Google API POST 请求已中止（{}）", url)
            }
        }
    }

    pub(in crate::gdrive) async fn post_json_with_retry_controlled(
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
                method: Method::POST,
                url,
                query,
                json_body: RetryJsonBody::Static(body),
                max_attempts: 7,
                retry_transient: true,
                max_retry_delay: None,
                response_mode: RetryResponseMode::LenientJsonSuccess,
                exhaust_label: "Google API POST",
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
