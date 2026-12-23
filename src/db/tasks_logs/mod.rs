#![warn(clippy::too_many_lines)]

mod approvals;
mod async_api;
mod logs;
mod media_catalog;
mod move_stash;
mod tasks;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

pub(crate) use approvals::{
    count_pending_approvals_by_kind_on_conn, refresh_pending_approval_metrics_on_conn,
    save_pending_approval_on_tx, EMBY_DELETE_APPROVAL_REASON_PREFIX,
};
pub use logs::OverviewCounts;
pub use move_stash::CrossDriveMoveStashRecord;
pub(crate) use tasks::record_task_delete_event_on_tx;
