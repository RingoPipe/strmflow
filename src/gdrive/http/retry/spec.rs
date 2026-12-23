use crate::gdrive::{ControlledJsonOutcome, RequestAbortCtx};
use reqwest::Method;
use std::time::Duration;

pub(in crate::gdrive) enum RetryResponseMode {
    /// Expect HTTP 200 OK and strictly parse JSON body.
    StrictJsonOk,
    /// Expect HTTP 200 OK and strictly parse JSON body without retrying after headers arrive.
    StrictJsonOkNoBodyRetry,
    /// Accept any 2xx status; genuinely empty body (204 or 0 bytes) falls back to `{}`.
    LenientJsonSuccess,
    /// Accept any 2xx status or HTTP 404 Not Found; drain bounded body and return `{}`.
    EmptyOrNotFoundSuccess,
}

pub(in crate::gdrive) enum RetryJsonBody<'a> {
    None,
    Static(&'a serde_json::Value),
    PerAttempt(&'a mut (dyn FnMut() -> serde_json::Value + Send)),
}

pub(in crate::gdrive) struct RetryRequestSpec<'a, 'b> {
    pub method: Method,
    pub url: &'a str,
    pub query: &'a [(&'a str, String)],
    pub json_body: RetryJsonBody<'b>,
    pub max_attempts: u32,
    pub retry_transient: bool,
    pub max_retry_delay: Option<Duration>,
    pub response_mode: RetryResponseMode,
    pub exhaust_label: &'a str,
    pub abort_ctx: Option<RequestAbortCtx<'a>>,
}

pub(super) struct AttemptCtx<'a> {
    pub url: &'a str,
    pub exhaust_label: &'a str,
    pub method_label: &'static str,
    pub attempt: u32,
    pub max_attempts: u32,
    pub retry_transient: bool,
    pub max_retry_delay: Option<Duration>,
    pub abort_ctx: Option<RequestAbortCtx<'a>>,
}

impl<'a> AttemptCtx<'a> {
    pub(super) fn from_spec(
        spec: &RetryRequestSpec<'a, '_>,
        method_label: &'static str,
        attempt: u32,
        max_attempts: u32,
    ) -> Self {
        Self {
            url: spec.url,
            exhaust_label: spec.exhaust_label,
            method_label,
            attempt,
            max_attempts,
            retry_transient: spec.retry_transient,
            max_retry_delay: spec.max_retry_delay,
            abort_ctx: spec.abort_ctx,
        }
    }

    pub(super) fn has_more_attempts(&self) -> bool {
        self.attempt + 1 < self.max_attempts
    }
}

pub(super) enum RetryStep {
    Complete(ControlledJsonOutcome),
    Continue(Option<String>),
}
