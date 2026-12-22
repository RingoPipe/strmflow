mod download;
mod notify;
mod shutdown;
mod upload;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

use crate::engine::SyncCoordinator;
use crate::metadata_transfer::MetadataTransferPipeline;
use crate::models::{DriveRecord, GoogleAccount, SyncTask};

pub(super) struct SyncTransferContext<'a> {
    pub(super) coord: &'a SyncCoordinator,
    pub(super) pipeline: &'a MetadataTransferPipeline,
    pub(super) drive: &'a DriveRecord,
    pub(super) acc: &'a GoogleAccount,
    pub(super) base_task: &'a SyncTask,
}

pub(super) use download::run_pooled_meta_downloads;
pub(super) use notify::emit_sync_notifications;
pub(super) use upload::run_pooled_meta_uploads;
