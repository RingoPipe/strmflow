mod files;
mod levels;
mod plan;
mod recursive;
mod types;

pub(super) use recursive::copy_cloud_folder_recursive_with_pool;

#[cfg(test)]
pub(in super::super) use levels::create_cloud_folder_levels;
#[cfg(test)]
pub(in super::super) use plan::{build_folder_file_jobs, partition_ready_folder_level};
#[cfg(test)]
pub(in super::super) use recursive::copy_cloud_folder_recursive;
#[cfg(test)]
pub(in super::super) use types::FolderCopyPool;
