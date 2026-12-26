#![warn(clippy::too_many_lines)]

mod approval;
mod dedupe;
mod drive;
mod execution;
mod media_migration;
mod task;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

pub use approval::{
    format_oversized_meta_reason, ApprovalBatchKind, CircuitBreakerMeta, PendingApprovalBatch,
    PendingOversizedMetaItem,
};
pub use dedupe::{
    is_truly_zero_byte_file, DedupeActionItem, DriveDedupeOptions, DriveDedupeReport,
    DriveDuplicatesSummary, DuplicateNodeBrief, DuplicateSiblingGroup, SizeMismatchPolicy,
};
pub use drive::{
    normalize_openlist_remote_path, CloudNode, CloudProviderType, DriveRecord,
    OpenListSourceConfig, OPENLIST_MASKED_SECRET,
};
pub use execution::{
    ActiveJob, DownstreamChangeEvent, DuplicateStrmConflict, DuplicateStrmPolicy,
    OversizedMetaSummary, RealtimeLogEvent, SyncExecutionStats, TaskRunJobOutcome,
    TaskRunStartResponse,
};
pub use media_migration::{
    MediaMetaCacheRecord, MediaMigrationCompletionScope, MediaMigrationConnectorClusterPolicy,
    MediaMigrationExecutionMode, MediaMigrationGranularity, MediaMigrationRule,
    MediaMigrationVersionPolicy, MediaSeriesOverrideRecord, PendingMediaMigrationItem,
    SharedMetaSyncMode,
};
pub use task::{
    CloudLinkType, MetaConflictPolicy, MetaDownloadSource, MetaLocalOnlyPolicy, StrmMode, SyncTask,
    SyncTriggerMode, TaskFolderMapping, DEFAULT_MAX_DELETE_COUNT, DEFAULT_MAX_DELETE_RATIO,
};
