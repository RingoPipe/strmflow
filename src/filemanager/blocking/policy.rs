use crate::engine::{
    SyncCoordinator, DEFAULT_BLOCKING_FS_BULK_TIMEOUT, DEFAULT_BLOCKING_FS_INTERACTIVE_TIMEOUT,
};
use std::time::Duration;

pub const BLOCKING_FS_INTERACTIVE_TIMEOUT: Duration = DEFAULT_BLOCKING_FS_INTERACTIVE_TIMEOUT;
pub const BLOCKING_FS_BULK_TIMEOUT: Duration = DEFAULT_BLOCKING_FS_BULK_TIMEOUT;

pub const BLOCKING_FS_TIMEOUT_PREFIX: &str = "文件系统超时：";
pub const BLOCKING_FS_UNAVAILABLE_PREFIX: &str = "文件系统不可用：";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockingFsTier {
    Interactive,
    Bulk,
}

impl BlockingFsTier {
    pub(super) fn timeout_for(self, coord: &SyncCoordinator) -> Duration {
        match self {
            Self::Interactive => coord.blocking_fs_interactive_timeout(),
            Self::Bulk => coord.blocking_fs_bulk_timeout(),
        }
    }
}

pub(super) fn format_timeout_budget(timeout: Duration) -> String {
    let secs = timeout.as_secs();
    if secs > 0 && timeout.subsec_millis() == 0 {
        format!("{}s", secs)
    } else {
        format!("{}ms", timeout.as_millis())
    }
}
