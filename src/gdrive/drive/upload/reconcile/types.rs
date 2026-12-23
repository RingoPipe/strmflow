use crate::models::CloudNode;
use std::time::Duration;

pub(super) enum ResumableQueryOutcome {
    Completed(CloudNode),
    CommittedOffset(u64),
    SessionGone(String),
    Unauthorized,
    RateLimited {
        retry_after: Option<Duration>,
        reason: &'static str,
    },
    TransientError,
    Aborted,
}

pub(in crate::gdrive::drive::upload) enum ReconcileOutcome {
    Completed(Box<CloudNode>),
    Adjusted,
    RetrySameChunk,
}
