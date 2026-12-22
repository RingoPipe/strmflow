mod pooled;
mod probe;
mod runtime;
mod shard;
mod single;

pub use pooled::{recommended_workers_for_nodes, ShardedPullCallbacks, ShardedPullConfig};
pub(in crate::gdrive) use runtime::ShardedPullRuntime;
pub use shard::{
    build_time_shards, split_time_shard_remaining, PooledPullPlan, PooledPullResult, TimeShard,
};
#[cfg(test)]
pub(in crate::gdrive) use shard::{ShardExecCtx, ShardPullOutcome};

use super::GoogleDriveHub;

/// Zero-cost borrowed client for full-drive tree pulling and sharded/calibrated tree traversal.
#[derive(Clone, Copy)]
pub struct GdriveTreeClient<'a> {
    pub(in crate::gdrive) hub: &'a GoogleDriveHub,
}

impl GdriveTreeClient<'_> {
    #[doc(hidden)]
    pub fn set_calibration_interval(&self, interval: std::time::Duration) {
        *self.hub.inner.calibration_interval.write() =
            interval.max(super::MIN_CALIBRATION_INTERVAL);
    }

    pub fn calibration_interval(&self) -> std::time::Duration {
        *self.hub.inner.calibration_interval.read()
    }
}
