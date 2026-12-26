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
use transfer_policy::{is_retryable_transfer_status, transfer_retry_reason, TRANSFER_MAX_RETRIES};
pub(super) use transfer_policy::{TransferRetryCtx, TransferSuccessOutcome};
#[cfg(test)]
pub(in crate::gdrive) use upload::ResumableUploadRequest;
pub use upload::ResumableUploadSpec;

use super::HubInner;
use anyhow::{bail, Result};
use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};

const DRIVE_PATH_SEGMENT_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'&')
    .add(b'+')
    .add(b'/')
    .add(b':')
    .add(b';')
    .add(b'<')
    .add(b'=')
    .add(b'>')
    .add(b'?')
    .add(b'@')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');

pub(super) fn validate_and_encode_drive_id(raw: &str, label: &str) -> Result<String> {
    if raw.bytes().any(|b| b.is_ascii_control()) {
        bail!("无效的 {}", label);
    }
    let id = raw.trim();
    if id.is_empty()
        || id == "."
        || id == ".."
        || id.contains("..")
        || id
            .bytes()
            .any(|b| b.is_ascii_whitespace() || matches!(b, b'/' | b'\\' | b'?' | b'#' | b'%'))
    {
        bail!("无效的 {}", label);
    }
    Ok(utf8_percent_encode(id, DRIVE_PATH_SEGMENT_ENCODE_SET).to_string())
}

pub(super) fn escape_drive_query_literal(raw: &str) -> String {
    raw.replace('\\', "\\\\").replace('\'', "\\'")
}

/// Zero-cost borrowed client for single-account Google Drive file, change, watch, download, and
/// resumable upload APIs.
#[derive(Clone, Copy)]
pub struct GdriveDriveClient<'a> {
    pub(in crate::gdrive) inner: &'a HubInner,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_and_encode_drive_id_and_query_escaping() {
        assert_eq!(
            validate_and_encode_drive_id("  0A-Drive_1.x ", "drive_id").unwrap(),
            "0A-Drive_1.x"
        );
        assert!(validate_and_encode_drive_id("", "file_id").is_err());
        assert!(validate_and_encode_drive_id("..", "file_id").is_err());
        assert!(validate_and_encode_drive_id("f1/../f2", "file_id").is_err());
        assert!(validate_and_encode_drive_id("f1?alt=media", "file_id").is_err());
        assert!(validate_and_encode_drive_id("f1#frag", "file_id").is_err());
        assert!(validate_and_encode_drive_id("f1%2f2", "file_id").is_err());
        assert!(validate_and_encode_drive_id("f1\r\n", "file_id").is_err());

        assert_eq!(
            escape_drive_query_literal(r"folder'with\quote"),
            r"folder\'with\\quote"
        );
    }
}
