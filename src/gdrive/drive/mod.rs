mod changes;
mod download;
mod files;
mod upload;

pub use changes::{DriveChangeEntry, SharedDriveBrief, WatchRegistration};
#[cfg(test)]
pub(in crate::gdrive) use download::MAX_DOWNLOAD_FILE_BYTES;
pub(in crate::gdrive) use download::{StreamDownloadOptions, StreamDownloadRetryPolicy};
pub use files::MetadataUploadSpec;
#[cfg(test)]
pub(in crate::gdrive) use upload::ResumableUploadRequest;
#[allow(unused_imports)]
pub use upload::{ResumableUploadSpec, RESUMABLE_UPLOAD_CHUNK_SIZE};

use super::GoogleDriveHub;

const TRANSFER_MAX_RETRIES: u32 = 4;

fn is_retryable_transfer_status(status: reqwest::StatusCode, err_text: &str) -> bool {
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
        return true;
    }
    if status == reqwest::StatusCode::FORBIDDEN {
        let low = err_text.to_ascii_lowercase();
        if (low.contains("ratelimitexceeded") || low.contains("userratelimitexceeded"))
            && !low.contains("downloadquotaexceeded")
            && !low.contains("dailylimitexceeded")
        {
            return true;
        }
    }
    false
}

impl GoogleDriveHub {
    fn transfer_backoff_duration(&self, attempt: u32) -> std::time::Duration {
        let jitter = rand::Rng::gen_range(&mut rand::thread_rng(), 150..650);
        let default_ms = ((1u64 << attempt.min(4)) * 1000).min(16_000) + jitter;
        self.compute_backoff_duration(default_ms)
    }
}
