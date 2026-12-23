use super::policy::{BLOCKING_FS_TIMEOUT_PREFIX, BLOCKING_FS_UNAVAILABLE_PREFIX};
use anyhow::{anyhow, Result};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub fn is_blocking_fs_timeout_error(msg: &str) -> bool {
    msg.starts_with(BLOCKING_FS_TIMEOUT_PREFIX)
}

pub fn is_blocking_fs_unavailable_error(msg: &str) -> bool {
    msg.starts_with(BLOCKING_FS_UNAVAILABLE_PREFIX)
}

pub(crate) fn blocking_fs_cancelled_error(task_label: &str) -> anyhow::Error {
    anyhow!(
        "{}{}已超时中止，请检查挂载点是否响应正常",
        BLOCKING_FS_TIMEOUT_PREFIX,
        task_label
    )
}

pub(crate) fn check_blocking_fs_cancelled(cancel: &AtomicBool, task_label: &str) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        return Err(blocking_fs_cancelled_error(task_label));
    }
    Ok(())
}

pub(super) struct CancelOnDrop {
    flag: Arc<AtomicBool>,
    armed: bool,
}

impl CancelOnDrop {
    pub(super) fn new(flag: Arc<AtomicBool>) -> Self {
        Self { flag, armed: true }
    }

    pub(super) fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if self.armed {
            self.flag.store(true, Ordering::Release);
        }
    }
}
