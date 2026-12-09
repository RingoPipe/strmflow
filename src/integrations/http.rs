use reqwest::RequestBuilder;
use std::collections::HashMap;
use std::time::Duration;

pub(super) fn normalize_base_url(raw: &str) -> &str {
    raw.trim().trim_end_matches('/')
}

pub(super) fn join_url(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        normalize_base_url(base),
        path.trim().trim_start_matches('/')
    )
}

pub(super) fn attach_custom_headers(
    mut req: RequestBuilder,
    headers: &HashMap<String, String>,
) -> RequestBuilder {
    for (k, v) in headers {
        if !k.trim().is_empty() {
            req = req.header(k.trim(), v.trim());
        }
    }
    req
}

pub(super) fn clamp_timeout_secs(seconds: u64, min_secs: u64, max_secs: u64) -> Duration {
    Duration::from_secs(seconds.clamp(min_secs, max_secs))
}
