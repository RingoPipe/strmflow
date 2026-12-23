#![warn(clippy::too_many_lines)]

mod checkpoint;
mod guards;

use std::time::Duration;

pub const SQLITE_JOURNAL_SIZE_LIMIT_BYTES: i64 = 64 * 1024 * 1024;
pub const BULK_WAL_CHECKPOINT_TIMEOUT: Duration = Duration::from_secs(3);
pub(super) const SQLITE_WRITER_BUSY_TIMEOUT: Duration = Duration::from_millis(5000);
