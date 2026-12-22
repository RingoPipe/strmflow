mod downloads;
mod listing;
mod mutations;
mod uploads;

pub use mutations::CopyFileRequest;
pub use uploads::UploadFileRequest;

use crate::models::{GoogleAccount, PoolScheduleStrategy};

/// Borrowed scheduling context shared across pooled Google Drive operations.
#[derive(Clone, Copy)]
pub struct PoolCallCtx<'a> {
    pub candidates: &'a [GoogleAccount],
    pub pool_key: &'a str,
    pub strategy: PoolScheduleStrategy,
    pub cooldown_base_secs: u64,
}
