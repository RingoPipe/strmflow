mod batch;
mod request;
mod response;

use super::super::IntegrationDispatcher;
use crate::job_control::JobControl;

pub const MAX_CONCURRENT_RCLONE_TARGETS: usize = 8;

struct RcloneDirRequest<'a> {
    dispatcher: &'a IntegrationDispatcher,
    url: &'a str,
    timeout: std::time::Duration,
    target_name: &'a str,
    username: &'a str,
    password: &'a str,
    sync_mode: bool,
    ctrl: Option<&'a JobControl>,
}

pub(in super::super) use batch::{notify_rclone, notify_rclone_report_with_control};
#[cfg(test)]
pub(super) use request::build_rclone_refresh_url;
