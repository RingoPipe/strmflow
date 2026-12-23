use super::DownloadTaskCtx;
use crate::gdrive::PoolErrorKind;
use anyhow::Result;
use std::sync::atomic::Ordering;

pub(super) fn record_download_feedback(
    ctx: &DownloadTaskCtx,
    use_local_mount: bool,
    res: &Result<()>,
) {
    match res {
        Ok(()) => {
            ctx.limiter.record_success();
        }
        Err(e) => {
            if !use_local_mount
                && crate::gdrive::classify_error(&e.to_string()) == PoolErrorKind::RateLimited
            {
                if let Some((prev, next)) = ctx.limiter.record_rate_limit() {
                    if let Some(ref cb) = ctx.on_rate_limit_backoff {
                        cb(prev, next);
                    }
                }
            }
        }
    }

    let done = ctx.done_cnt.fetch_add(1, Ordering::Relaxed) + 1;
    if let Some(ref cb) = ctx.on_progress {
        cb(done, ctx.total, ctx.limiter.current_cap());
    }
}
