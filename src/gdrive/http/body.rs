use crate::gdrive::{AbortReason, RequestAbortCtx};
use reqwest::Response;

pub(in crate::gdrive) const MAX_GDRIVE_JSON_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
pub(in crate::gdrive) const MAX_OAUTH_TOKEN_RESPONSE_BYTES: usize = 256 * 1024;
pub(in crate::gdrive) const MAX_GDRIVE_ERROR_BODY_BYTES: usize = 64 * 1024;
pub(in crate::gdrive) const MAX_GDRIVE_DRAIN_BYTES: usize = 64 * 1024;

pub(in crate::gdrive) enum BoundedBodyError {
    Aborted(AbortReason),
    TooLarge {
        max_bytes: usize,
        actual: Option<u64>,
    },
    Transport(reqwest::Error),
}

impl BoundedBodyError {
    pub(in crate::gdrive) fn format_too_large(max_bytes: usize, actual: Option<u64>) -> String {
        match actual {
            Some(len) => format!(
                "响应体 Content-Length ({} 字节) 超过 {} 字节上限",
                len, max_bytes
            ),
            None => format!("响应体超过 {} 字节上限", max_bytes),
        }
    }
}

pub(in crate::gdrive) async fn read_bounded_bytes(
    mut resp: Response,
    max_bytes: usize,
    abort_ctx: Option<RequestAbortCtx<'_>>,
) -> std::result::Result<Vec<u8>, BoundedBodyError> {
    if let Some(ctx) = abort_ctx {
        if let Some(reason) = ctx.check_aborted() {
            return Err(BoundedBodyError::Aborted(reason));
        }
    }
    if let Some(len) = resp.content_length() {
        if len > max_bytes as u64 {
            return Err(BoundedBodyError::TooLarge {
                max_bytes,
                actual: Some(len),
            });
        }
    }
    let cap = resp
        .content_length()
        .map(|len| usize::try_from(len).unwrap_or(max_bytes).min(max_bytes))
        .unwrap_or(0)
        .min(64 * 1024);
    let mut buf = Vec::with_capacity(cap);
    loop {
        let next_chunk = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
            tokio::select! {
                biased;
                reason = ctx.wait_aborted() => return Err(BoundedBodyError::Aborted(reason)),
                chunk = resp.chunk() => chunk,
            }
        } else {
            resp.chunk().await
        };
        match next_chunk {
            Ok(Some(chunk)) => {
                if buf.len().saturating_add(chunk.len()) > max_bytes {
                    return Err(BoundedBodyError::TooLarge {
                        max_bytes,
                        actual: None,
                    });
                }
                buf.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(e) => return Err(BoundedBodyError::Transport(e.without_url())),
        }
    }
    Ok(buf)
}

pub(in crate::gdrive) async fn read_bounded_error_text(
    mut resp: Response,
    max_bytes: usize,
    abort_ctx: Option<RequestAbortCtx<'_>>,
) -> std::result::Result<String, AbortReason> {
    if let Some(ctx) = abort_ctx {
        if let Some(reason) = ctx.check_aborted() {
            return Err(reason);
        }
    }
    let cap = resp
        .content_length()
        .map(|len| usize::try_from(len).unwrap_or(max_bytes).min(max_bytes))
        .unwrap_or(0)
        .min(64 * 1024);
    let mut buf = Vec::with_capacity(cap);
    while buf.len() < max_bytes {
        let next_chunk = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
            tokio::select! {
                biased;
                reason = ctx.wait_aborted() => return Err(reason),
                chunk = resp.chunk() => chunk,
            }
        } else {
            resp.chunk().await
        };
        match next_chunk {
            Ok(Some(chunk)) => {
                let remaining = max_bytes - buf.len();
                if chunk.len() <= remaining {
                    buf.extend_from_slice(&chunk);
                } else {
                    buf.extend_from_slice(&chunk[..remaining]);
                    break;
                }
            }
            _ => break,
        }
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

pub(in crate::gdrive) async fn drain_and_discard_response(
    mut resp: Response,
    max_bytes: usize,
    abort_ctx: Option<RequestAbortCtx<'_>>,
) -> std::result::Result<(), AbortReason> {
    if let Some(ctx) = abort_ctx {
        if let Some(reason) = ctx.check_aborted() {
            return Err(reason);
        }
    }
    if resp
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return Ok(());
    }
    let mut drained = 0usize;
    while drained < max_bytes {
        let next_chunk = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
            tokio::select! {
                biased;
                reason = ctx.wait_aborted() => return Err(reason),
                chunk = resp.chunk() => chunk,
            }
        } else {
            resp.chunk().await
        };
        match next_chunk {
            Ok(Some(chunk)) => {
                drained = drained.saturating_add(chunk.len());
            }
            _ => break,
        }
    }
    Ok(())
}
