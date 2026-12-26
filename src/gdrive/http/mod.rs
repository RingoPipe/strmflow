mod body;
mod errors;
mod methods;
mod pacing;
mod retry;

pub(in crate::gdrive) use body::{
    drain_and_discard_response, read_bounded_bytes, read_bounded_error_text, BoundedBodyError,
    MAX_GDRIVE_DRAIN_BYTES, MAX_GDRIVE_ERROR_BODY_BYTES, MAX_GDRIVE_JSON_RESPONSE_BYTES,
    MAX_OAUTH_TOKEN_RESPONSE_BYTES,
};
pub(in crate::gdrive) use errors::extract_google_api_error_summary;
pub use errors::format_google_api_hard_error;
pub(in crate::gdrive) use methods::UnrestrictedPostOptions;
#[cfg(test)]
pub(in crate::gdrive) use pacing::parse_retry_after_at;
pub(in crate::gdrive) use pacing::{compute_rate_limit_delay, DEFAULT_MAX_RETRY_AFTER};
pub(in crate::gdrive) use retry::{RetryJsonBody, RetryRequestSpec, RetryResponseMode};
