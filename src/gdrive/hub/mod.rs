mod builder;
mod controls;
mod endpoints;
mod state;

pub use state::PoolErrorHook;
#[cfg(test)]
pub(in crate::gdrive) use state::TestOverrides;
pub(in crate::gdrive) use state::{clock_now, AccountRuntimeState, HubInner, PoolState};

use std::sync::Arc;
use std::time::Duration;

pub const DEFAULT_API_BASE_URL: &str = "https://www.googleapis.com";
pub const DEFAULT_OAUTH_BASE_URL: &str = "https://oauth2.googleapis.com";
pub const DEFAULT_CALIBRATION_INTERVAL: Duration = Duration::from_secs(4);
pub(in crate::gdrive) const MIN_CALIBRATION_INTERVAL: Duration = Duration::from_millis(10);

#[derive(Clone)]
pub struct GoogleDriveHub {
    pub(in crate::gdrive) inner: Arc<HubInner>,
}
