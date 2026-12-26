mod bytes;
mod file;
mod part_file;
mod stream;

use super::TRANSFER_MAX_RETRIES;
use crate::job_control::JobControl;

/// Hard safety ceiling for in-memory `download_file_bytes` calls (64 MiB).
/// Any larger file must stream directly to disk via `download_file_to_path`.
pub const MAX_DOWNLOAD_FILE_BYTES: usize = 64 * 1024 * 1024;

/// Controls inner HTTP retry, backoff sleep, and mid-stream resume limits for
/// streaming Google Drive downloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gdrive) struct StreamDownloadRetryPolicy {
    pub max_http_attempts: u32,
    pub sleep_on_retry: bool,
    pub max_stream_attempts: u32,
}

impl StreamDownloadRetryPolicy {
    /// Full single-account retry policy used for direct callers and 1-account pools.
    pub const fn full() -> Self {
        Self {
            max_http_attempts: TRANSFER_MAX_RETRIES,
            sleep_on_retry: true,
            max_stream_attempts: TRANSFER_MAX_RETRIES,
        }
    }

    /// Fail-fast policy for multi-account pooled streaming calls: stop after 1 HTTP
    /// attempt on retryable errors with zero inner sleep and cap mid-stream resume
    /// so inner retries cannot multiply before `execute_pooled` rotates accounts.
    pub const fn fail_fast() -> Self {
        Self {
            max_http_attempts: 1,
            sleep_on_retry: false,
            max_stream_attempts: 2,
        }
    }

    /// Selects fail-fast when the pool has backup accounts, otherwise preserves full retries.
    pub const fn for_pool_size(candidate_count: usize) -> Self {
        if candidate_count > 1 {
            Self::fail_fast()
        } else {
            Self::full()
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::gdrive) struct StreamDownloadOptions<'a> {
    pub range_header: Option<&'a str>,
    pub policy: StreamDownloadRetryPolicy,
    pub control: Option<&'a JobControl>,
}

#[cfg(test)]
mod tests {
    use super::StreamDownloadRetryPolicy;

    #[test]
    fn test_stream_download_retry_policy_for_pool_size() {
        assert_eq!(
            StreamDownloadRetryPolicy::for_pool_size(0),
            StreamDownloadRetryPolicy::full()
        );
        assert_eq!(
            StreamDownloadRetryPolicy::for_pool_size(1),
            StreamDownloadRetryPolicy::full()
        );
        assert_eq!(
            StreamDownloadRetryPolicy::for_pool_size(2),
            StreamDownloadRetryPolicy::fail_fast()
        );
        assert_eq!(
            StreamDownloadRetryPolicy::for_pool_size(16),
            StreamDownloadRetryPolicy::fail_fast()
        );
    }
}
