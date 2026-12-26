use anyhow::{bail, Result};
use reqwest::Response;
use serde::de::DeserializeOwned;

pub(in crate::integrations) const MAX_CONTROL_RESPONSE_BYTES: usize = 256 * 1024;
pub(in crate::integrations) const MAX_WORKFLOW_RESPONSE_BYTES: usize = 1024 * 1024;
pub(in crate::integrations) const MAX_JSON_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
pub(in crate::integrations) const MAX_DRAIN_BYTES: usize = 64 * 1024;

pub(in crate::integrations) async fn read_bounded_text(
    mut resp: Response,
    max_bytes: usize,
) -> std::result::Result<String, reqwest::Error> {
    if max_bytes == 0 {
        return Ok(String::new());
    }
    let cap = resp
        .content_length()
        .map(|len| usize::try_from(len).unwrap_or(max_bytes).min(max_bytes))
        .unwrap_or(0)
        .min(64 * 1024);
    let mut buf = Vec::with_capacity(cap);
    while let Some(chunk) = resp.chunk().await.map_err(reqwest::Error::without_url)? {
        if buf.len() >= max_bytes {
            break;
        }
        let remaining = max_bytes - buf.len();
        if chunk.len() <= remaining {
            buf.extend_from_slice(&chunk);
        } else {
            buf.extend_from_slice(&chunk[..remaining]);
            break;
        }
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

pub(in crate::integrations) async fn read_bounded_json<T: DeserializeOwned>(
    mut resp: Response,
    max_bytes: usize,
) -> Result<T> {
    if let Some(len) = resp.content_length() {
        if len > max_bytes as u64 {
            bail!(
                "response body content-length {} exceeds {} byte limit",
                len,
                max_bytes
            );
        }
    }
    let cap = resp
        .content_length()
        .map(|len| usize::try_from(len).unwrap_or(max_bytes).min(max_bytes))
        .unwrap_or(0)
        .min(64 * 1024);
    let mut buf = Vec::with_capacity(cap);
    while let Some(chunk) = resp.chunk().await.map_err(reqwest::Error::without_url)? {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            bail!("response body exceeds {} byte limit", max_bytes);
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(serde_json::from_slice(&buf)?)
}

pub(in crate::integrations) async fn drain_and_discard(mut resp: Response, max_bytes: usize) {
    if resp
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return;
    }
    let mut drained = 0usize;
    while drained < max_bytes {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                drained = drained.saturating_add(chunk.len());
            }
            _ => break,
        }
    }
}
