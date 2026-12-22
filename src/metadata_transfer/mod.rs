mod concurrency;
mod download;
mod preload;
mod types;
mod upload;

#[cfg(test)]
mod tests;

use crate::db::Database;
use crate::gdrive::GoogleDriveHub;

pub use crate::path_utils::{atomic_copy_file, atomic_write_file, replace_file_atomically};
pub(crate) use concurrency::{AdaptiveSlotLimiter, CancelOnDrop};
pub use preload::{
    UploadPreloadBudget, UPLOAD_PRELOAD_MAX_BATCH_BYTES, UPLOAD_PRELOAD_MAX_FILE_BYTES,
};
pub use types::{
    DownloadProgressCb, LocalMountResolver, MetaDownloadItem, MetaDownloadOptions,
    MetaDownloadOutcome, MetaReadPool, MetaUploadItem, MetaUploadOptions, MetaUploadOutcome,
    MetaWritePool, RateLimitBackoffCb,
};

/// Shared concurrent metadata download and upload pipeline used by both the sync engine
/// and the File Manager. Provides SA-pooled failover, local-mount fallback copying,
/// dynamic 429 concurrency backoff, cooperative `JobControl` pause/cancel, progress
/// callbacks, and SQLite self-upload recording.
#[derive(Clone)]
pub struct MetadataTransferPipeline {
    pub(super) gdrive: GoogleDriveHub,
    pub(super) db: Database,
}

impl MetadataTransferPipeline {
    pub fn new(gdrive: GoogleDriveHub, db: Database) -> Self {
        Self { gdrive, db }
    }
}
