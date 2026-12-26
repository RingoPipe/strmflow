use super::response::SuccessResponseOutcome;
use super::spec::{AttemptCtx, RetryJsonBody, RetryRequestSpec, RetryStep};
use crate::gdrive::transport::redact_url_for_display;
use crate::gdrive::{ControlledJsonOutcome, ControlledTokenOutcome, HubInner};
use crate::models::GoogleAccount;
use anyhow::{bail, Result};

impl HubInner {
    /// Unified HTTP retry engine for all Google Drive, GCP IAM, and Org Group JSON requests.
    /// Handles per-account rate-slot pacing, 401 token refresh (`attempt < 2`), 429/403 rate-limit
    /// and 5xx exponential backoff with jitter, transport error retries, and interruptible aborts.
    pub(in crate::gdrive) async fn execute_json_request_with_retry(
        &self,
        acc: &GoogleAccount,
        spec: RetryRequestSpec<'_, '_>,
    ) -> Result<ControlledJsonOutcome> {
        Box::pin(self.execute_json_request_with_retry_inner(acc, spec)).await
    }

    async fn execute_json_request_with_retry_inner(
        &self,
        acc: &GoogleAccount,
        mut spec: RetryRequestSpec<'_, '_>,
    ) -> Result<ControlledJsonOutcome> {
        let client = self.get_client();
        let max_attempts = spec.max_attempts.max(1);
        let method_label = crate::metrics::normalize_http_method(spec.method.as_str());
        let mut last_retry_label: Option<String> = None;

        for attempt in 0..max_attempts {
            if let Some(ctx) = spec.abort_ctx {
                if let Some(reason) = ctx.check_aborted() {
                    return Ok(ControlledJsonOutcome::Aborted(reason));
                }
            }
            if let Err(reason) = self
                .acquire_rate_slot_for_controlled(acc, spec.abort_ctx)
                .await
            {
                return Ok(ControlledJsonOutcome::Aborted(reason));
            }
            let token = match self
                .auth()
                .get_access_token_controlled(acc, false, spec.abort_ctx)
                .await?
            {
                ControlledTokenOutcome::Token(tok) => tok,
                ControlledTokenOutcome::Aborted(reason) => {
                    return Ok(ControlledJsonOutcome::Aborted(reason));
                }
            };

            let mut req_builder = client
                .request(spec.method.clone(), spec.url)
                .bearer_auth(&token)
                .query(spec.query);
            match &mut spec.json_body {
                RetryJsonBody::None => {}
                RetryJsonBody::Static(body) => {
                    req_builder = req_builder.json(body);
                }
                RetryJsonBody::PerAttempt(build_body) => {
                    let body = build_body();
                    req_builder = req_builder.json(&body);
                }
            }
            let req_fut = req_builder.send();
            let res = if let Some(ctx) = spec.abort_ctx.filter(|c| c.is_active()) {
                tokio::select! {
                    biased;
                    reason = ctx.wait_aborted() => return Ok(ControlledJsonOutcome::Aborted(reason)),
                    r = req_fut => r,
                }
            } else {
                req_fut.await
            };

            let attempt_ctx = AttemptCtx::from_spec(&spec, method_label, attempt, max_attempts);
            let step = match res {
                Ok(resp) => match self
                    .handle_success_response(resp, &spec.response_mode, &attempt_ctx)
                    .await?
                {
                    SuccessResponseOutcome::Handled(step) => step,
                    SuccessResponseOutcome::NotSuccess(resp) => {
                        self.handle_error_response(acc, resp, &attempt_ctx).await?
                    }
                },
                Err(e) => self.handle_transport_error(e, &attempt_ctx).await?,
            };

            match step {
                RetryStep::Complete(outcome) => return Ok(outcome),
                RetryStep::Continue(label) => {
                    if let Some(new_label) = label {
                        last_retry_label = Some(new_label);
                    }
                }
            }
        }

        let safe_url = redact_url_for_display(spec.url);
        if let Some(label) = last_retry_label {
            bail!(
                "{} 超过最大重试次数 ({})（{}）",
                spec.exhaust_label,
                label,
                safe_url
            )
        }
        bail!("{} 超过最大重试次数（{}）", spec.exhaust_label, safe_url)
    }
}
