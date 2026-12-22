use super::swap::{
    cleanup_stale_backup, is_transient_rename_lock_error, resolve_canonical_current_exe,
};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

const STALE_BACKUP_CLEANUP_ATTEMPTS: usize = 10;
const STALE_BACKUP_CLEANUP_RETRY_DELAY: Duration = Duration::from_millis(500);
pub const SELF_UPDATE_TEMP_DIR_PREFIX: &str = "strmflow-self-update-";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct UpdaterCleanupReport {
    pub removed_files: usize,
    pub removed_dirs: usize,
}

pub(super) fn cleanup_stale_update_artifacts_impl(
    exe_path: Option<&Path>,
    temp_dir: &Path,
    remove_backup: bool,
) -> UpdaterCleanupReport {
    let mut report = UpdaterCleanupReport::default();

    if let Some(exe) = exe_path {
        if let (Some(parent), Some(file_name)) =
            (exe.parent(), exe.file_name().and_then(|s| s.to_str()))
        {
            let mut candidates = Vec::with_capacity(2);
            candidates.push(parent.join(format!(".{}.update.tmp", file_name)));
            if remove_backup {
                candidates.push(parent.join(format!("{}.bak", file_name)));
            }
            for path in candidates {
                let is_file =
                    std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_file());
                if !is_file {
                    continue;
                }
                match std::fs::remove_file(&path) {
                    Ok(()) => report.removed_files += 1,
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(err) => {
                        tracing::warn!(
                            path = %path.display(),
                            error = %err,
                            "Failed to remove stale updater artifact file on startup"
                        );
                    }
                }
            }
        }
    }

    match std::fs::read_dir(temp_dir) {
        Ok(rd) => {
            for entry in rd.flatten() {
                let name = entry.file_name();
                if !name
                    .to_string_lossy()
                    .starts_with(SELF_UPDATE_TEMP_DIR_PREFIX)
                {
                    continue;
                }
                let is_dir = entry.file_type().is_ok_and(|ft| ft.is_dir());
                if !is_dir {
                    continue;
                }
                let path = entry.path();
                match std::fs::remove_dir_all(&path) {
                    Ok(()) => report.removed_dirs += 1,
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(err) => {
                        tracing::warn!(
                            path = %path.display(),
                            error = %err,
                            "Failed to remove stale updater temp directory on startup"
                        );
                    }
                }
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => {
            tracing::warn!(
                path = %temp_dir.display(),
                error = %err,
                "Failed to scan temp directory for stale updater folders on startup"
            );
        }
    }

    report
}

/// Best-effort cleanup of stale updater artifacts beside `exe_path` (`<exe>.bak`,
/// `.<exe>.update.tmp`) and leftover `strmflow-self-update-*` folders inside `temp_dir`.
pub fn cleanup_stale_update_artifacts_in(
    exe_path: Option<&Path>,
    temp_dir: &Path,
) -> UpdaterCleanupReport {
    cleanup_stale_update_artifacts_impl(exe_path, temp_dir, true)
}

/// Best-effort startup cleanup for stale native-binary self-update leftovers (`.update.tmp`
/// and `strmflow-self-update-*` temp directories). Stale `<exe>.bak` files are cleaned up
/// asynchronously via `spawn_stale_backup_cleanup` after the server binds so Windows does not
/// log a spurious synchronous warning while the previous process is still exiting.
pub fn cleanup_stale_update_artifacts() -> UpdaterCleanupReport {
    let current_exe = resolve_canonical_current_exe()
        .ok()
        .or_else(|| std::env::current_exe().ok());
    let temp_dir = std::env::temp_dir();
    cleanup_stale_update_artifacts_impl(current_exe.as_deref(), &temp_dir, false)
}

/// Spawns a best-effort background task to remove any leftover `.bak` file from a prior update.
/// Retries briefly on transient permission/sharing errors (e.g. while the previous Windows
/// process finishes exiting).
pub fn spawn_stale_backup_cleanup(target_exe: PathBuf) {
    tokio::spawn(async move {
        for attempt in 0..STALE_BACKUP_CLEANUP_ATTEMPTS {
            let exe = target_exe.clone();
            let res = tokio::task::spawn_blocking(move || cleanup_stale_backup(&exe)).await;
            match res {
                Ok(Ok(true)) => {
                    tracing::info!(
                        exe = %target_exe.display(),
                        "Cleaned up stale self-update .bak backup file"
                    );
                    return;
                }
                Ok(Ok(false)) => return,
                Ok(Err(err)) => {
                    let retryable = is_transient_rename_lock_error(&err);
                    if !retryable || attempt + 1 >= STALE_BACKUP_CLEANUP_ATTEMPTS {
                        tracing::debug!(
                            exe = %target_exe.display(),
                            error = %err,
                            "Unable to remove stale self-update .bak backup file"
                        );
                        return;
                    }
                }
                Err(_) => return,
            }
            tokio::time::sleep(STALE_BACKUP_CLEANUP_RETRY_DELAY).await;
        }
    });
}

pub(super) struct TempFileGuard {
    path: PathBuf,
    armed: bool,
}

impl TempFileGuard {
    pub(super) fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    pub(super) fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

pub(super) struct TempDirGuard {
    path: PathBuf,
    armed: bool,
}

impl TempDirGuard {
    pub(super) fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    pub(super) fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let path = std::mem::take(&mut self.path);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn_blocking(move || {
                let _ = std::fs::remove_dir_all(&path);
            });
        } else {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

pub(super) struct SyncTempDirGuard(pub(super) PathBuf);

impl Drop for SyncTempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
