#![warn(clippy::too_many_lines)]

mod control;
mod dispatch;
mod plan;
mod response;

#[cfg(test)]
mod tests;

pub(super) use control::{
    full_refresh_rclone_targets, full_refresh_rclone_targets_report, test_or_full_refresh_rclone,
};
pub use dispatch::MAX_CONCURRENT_RCLONE_TARGETS;
pub(super) use dispatch::{notify_rclone, notify_rclone_report_with_control};
pub(super) use plan::plan_rclone_refreshes;
pub use plan::{RcloneRefreshHint, MAX_RCLONE_REFRESH_DIRS};
