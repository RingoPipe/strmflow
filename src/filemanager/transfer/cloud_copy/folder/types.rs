use crate::gdrive::PoolCallCtx;
use crate::models::{CloudNode, GoogleAccount, PoolScheduleStrategy};
use std::fmt;

pub(in crate::filemanager::transfer::cloud_copy) struct FolderCopyError {
    pub(in crate::filemanager::transfer::cloud_copy) error: anyhow::Error,
    pub(in crate::filemanager::transfer::cloud_copy) new_root: Option<CloudNode>,
    pub(in crate::filemanager::transfer::cloud_copy) mutated_count: usize,
    pub(in crate::filemanager::transfer::cloud_copy) rolled_back: bool,
}

impl fmt::Display for FolderCopyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.error)
    }
}

pub(in crate::filemanager::transfer) struct FolderCopyPool<'a> {
    pub(in crate::filemanager::transfer) dst_drive_id: &'a str,
    pub(in crate::filemanager::transfer) write_accts: &'a [GoogleAccount],
    pub(in crate::filemanager::transfer) pool_key: &'a str,
    pub(in crate::filemanager::transfer) strategy: PoolScheduleStrategy,
    pub(in crate::filemanager::transfer) cooldown_secs: u64,
    pub(in crate::filemanager::transfer) persist_to_db: bool,
}

impl<'a> FolderCopyPool<'a> {
    pub(super) fn call_ctx(&self) -> PoolCallCtx<'a> {
        PoolCallCtx {
            candidates: self.write_accts,
            pool_key: self.pool_key,
            strategy: self.strategy,
            cooldown_base_secs: self.cooldown_secs,
        }
    }
}
