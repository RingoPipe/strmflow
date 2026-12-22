mod classify;
mod execute;
mod health;
mod operations;
mod select;

pub use classify::{
    classify_drive_scoped_error, classify_error, classify_error_for_op, PoolErrorKind,
};
pub(in crate::gdrive) use execute::{
    PooledCallOptions, DEFAULT_MAX_POOL_COOLDOWN_WAIT, MAX_RATE_LIMIT_FAILOVER_HITS,
};
pub use health::{AccountCallGuard, DEFAULT_DRIVE_DENIAL_TTL};
pub use operations::{CopyFileRequest, PoolCallCtx, UploadFileRequest};
pub(in crate::gdrive) use select::{
    format_all_cooling_error, PoolBeginOutcome, PoolSelectionOutcome,
};

use super::HubInner;

/// Zero-cost borrowed client for multi-account pool scheduling, health tracking, and pooled Drive
/// operations with automatic failover.
#[derive(Clone, Copy)]
pub struct GdrivePoolClient<'a> {
    pub(in crate::gdrive) inner: &'a HubInner,
}
