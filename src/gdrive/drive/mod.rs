mod changes;
mod download;
mod files;
mod transfer_policy;
mod transfer_retry;
mod upload;

pub(crate) use changes::check_incomplete_search;
#[cfg(test)]
pub(crate) use changes::should_include_change_for_drive;
pub use changes::{
    watch_register_http_error, DriveChangeEntry, SharedDriveBrief, WatchRegistration,
};
#[cfg(test)]
pub(in crate::gdrive) use download::MAX_DOWNLOAD_FILE_BYTES;
pub(in crate::gdrive) use download::{StreamDownloadOptions, StreamDownloadRetryPolicy};
pub(in crate::gdrive) use files::parse_file_json;
pub use files::{classify_drive_capabilities, MetadataUploadSpec};
use transfer_policy::{is_retryable_transfer_status, TRANSFER_MAX_RETRIES};
pub(super) use transfer_policy::{TransferRetryCtx, TransferSuccessOutcome};
#[cfg(test)]
pub(in crate::gdrive) use upload::ResumableUploadRequest;
#[allow(unused_imports)]
pub use upload::{ResumableUploadSpec, RESUMABLE_UPLOAD_CHUNK_SIZE};

use super::HubInner;

/// Zero-cost borrowed client for single-account Google Drive file, change, watch, download, and
/// resumable upload APIs.
#[derive(Clone, Copy)]
pub struct GdriveDriveClient<'a> {
    pub(in crate::gdrive) inner: &'a HubInner,
}
