#![warn(clippy::too_many_lines)]

mod cloud_plan;
mod cloud_sync;
mod cloud_transfer;
mod local_organize;
mod notify;
mod strm_compare;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

pub use cloud_sync::sync_selected_from_cloud;
pub use local_organize::organize_local_dir;
pub use notify::notify_refresh_paths;
pub use strm_compare::compare_cloud_vs_local_strm;
