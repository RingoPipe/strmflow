use std::path::{Path, PathBuf};

pub(in crate::engine) const META_STAGE_DIR_PREFIX: &str = ".strmflow_stage_";

pub(in crate::engine::full_sync) fn compact_meta_stage_dir_name() -> String {
    format!(
        "{}{}",
        META_STAGE_DIR_PREFIX,
        crate::path_utils::compact_temp_token()
    )
}

pub(in crate::engine::full_sync) fn remove_stage_dir_with_retry(dir: &Path) {
    let io_dir = crate::path_utils::to_windows_io_path(dir);
    // On Unix (ENOTEMPTY) or Windows (ERROR_SHARING_VIOLATION), aborted child tasks
    // may still be closing or unlinking files in spawn_blocking. Retry briefly off
    // the Tokio worker thread until handles are released.
    for attempt in 0..10u32 {
        match std::fs::remove_dir_all(io_dir.as_ref()) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) if attempt < 9 => {
                let delay_ms = (5u64 << attempt.min(5)).min(50);
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            }
            Err(e) => {
                tracing::warn!(
                    path = %dir.display(),
                    error = %e,
                    "Failed to remove metadata staging directory after retries"
                );
                return;
            }
        }
    }
}

pub(in crate::engine) struct StageDirGuard {
    dir: Option<PathBuf>,
}

impl StageDirGuard {
    pub(in crate::engine) fn new(dir: PathBuf) -> Self {
        Self { dir: Some(dir) }
    }

    pub(super) async fn cleanup_async(&mut self) {
        if let Some(dir) = self.dir.take() {
            let _ = tokio::task::spawn_blocking(move || remove_stage_dir_with_retry(&dir)).await;
        }
    }
}

impl Drop for StageDirGuard {
    fn drop(&mut self) {
        if let Some(dir) = self.dir.take() {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn_blocking(move || remove_stage_dir_with_retry(&dir));
            } else {
                remove_stage_dir_with_retry(&dir);
            }
        }
    }
}
