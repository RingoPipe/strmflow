mod batch;
mod request;
mod response;

pub const MAX_CONCURRENT_RCLONE_TARGETS: usize = 8;

pub(in super::super) use batch::{notify_rclone, notify_rclone_report_with_control};
