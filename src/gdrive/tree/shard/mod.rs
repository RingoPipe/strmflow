mod fetch;
mod partition;
mod query;
mod types;

#[cfg(test)]
mod tests;

pub use partition::{build_time_shards, split_time_shard_remaining};
pub use types::{PooledPullPlan, PooledPullResult, TimeShard};
pub(in crate::gdrive) use types::{ShardExecCtx, ShardPullOutcome, ShardSplitCtx};
