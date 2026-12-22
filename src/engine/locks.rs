use super::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::{bail, Result};
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) async fn sleep_cancellable(
    dur: std::time::Duration,
    ctrl: Option<&JobControl>,
) -> Result<()> {
    if let Some(c) = ctrl {
        if c.is_cancelled() {
            bail!("任务已取消");
        }
        tokio::select! {
            biased;
            _ = c.cancelled() => bail!("任务已取消"),
            _ = tokio::time::sleep(dur) => Ok(()),
        }
    } else {
        tokio::time::sleep(dur).await;
        Ok(())
    }
}

pub(super) async fn lock_mutex_cancellable<'a>(
    mutex: &'a tokio::sync::Mutex<()>,
    ctrl: Option<&JobControl>,
) -> Result<tokio::sync::MutexGuard<'a, ()>> {
    if let Some(c) = ctrl {
        if c.is_cancelled() {
            bail!("任务已取消");
        }
        tokio::select! {
            biased;
            _ = c.cancelled() => bail!("任务已取消"),
            guard = mutex.lock() => Ok(guard),
        }
    } else {
        Ok(mutex.lock().await)
    }
}

pub(super) async fn lock_mutex_owned_cancellable(
    mutex: Arc<tokio::sync::Mutex<()>>,
    ctrl: Option<&JobControl>,
) -> Result<tokio::sync::OwnedMutexGuard<()>> {
    if let Some(c) = ctrl {
        if c.is_cancelled() {
            bail!("任务已取消");
        }
        tokio::select! {
            biased;
            _ = c.cancelled() => bail!("任务已取消"),
            guard = mutex.lock_owned() => Ok(guard),
        }
    } else {
        Ok(mutex.lock_owned().await)
    }
}

/// Path-prefix-aware async directory lock manager for `strm_dir_locks`.
///
/// Acquires an entire set of normalized directory paths atomically (eliminating AB-BA deadlocks
/// across multi-root tasks), serializes overlapping parent/child subtrees (e.g. `/Media/strm` vs
/// `/Media/strm/sub`), allows disjoint sibling paths (e.g. `/Media/strm` vs `/Media/strm2`) to
/// execute concurrently, and supports cooperative `JobControl` cancellation.
#[derive(Clone, Default)]
pub(super) struct StrmDirLockManager {
    active: Arc<Mutex<Vec<String>>>,
    notify: Arc<tokio::sync::Notify>,
}

pub(crate) struct StrmDirLockGuard {
    manager: StrmDirLockManager,
    keys: Vec<String>,
}

impl Drop for StrmDirLockGuard {
    fn drop(&mut self) {
        if self.keys.is_empty() {
            return;
        }
        {
            let mut active = self.manager.active.lock();
            for key in &self.keys {
                if let Some(pos) = active.iter().position(|existing| existing == key) {
                    active.swap_remove(pos);
                }
            }
        }
        self.manager.notify.notify_waiters();
    }
}

impl StrmDirLockManager {
    pub(super) fn new() -> Self {
        Self {
            active: Arc::new(Mutex::new(Vec::new())),
            notify: Arc::new(tokio::sync::Notify::new()),
        }
    }

    pub(super) fn paths_overlap(a: &str, b: &str) -> bool {
        if a == b {
            return true;
        }
        let is_ancestor = |parent: &str, child: &str| -> bool {
            if parent == "/" {
                child.starts_with('/')
            } else if parent.ends_with('/') {
                child.starts_with(parent)
            } else {
                child.len() > parent.len()
                    && child.starts_with(parent)
                    && child.as_bytes()[parent.len()] == b'/'
            }
        };
        is_ancestor(a, b) || is_ancestor(b, a)
    }

    pub(super) fn canonical_lock_keys(dirs: &[PathBuf]) -> Vec<String> {
        let mut raw_keys: Vec<String> = dirs
            .iter()
            .map(|d| SyncCoordinator::normalize_strm_dir_key(d))
            .filter(|k| !k.is_empty())
            .collect();
        raw_keys.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
        raw_keys.dedup();
        let mut minimal: Vec<String> = Vec::with_capacity(raw_keys.len());
        for key in raw_keys {
            if !minimal
                .iter()
                .any(|parent| Self::paths_overlap(parent, &key))
            {
                minimal.push(key);
            }
        }
        minimal
    }

    pub(super) fn try_lock_dirs(&self, dirs: &[PathBuf]) -> Option<StrmDirLockGuard> {
        let keys = Self::canonical_lock_keys(dirs);
        if keys.is_empty() {
            return Some(StrmDirLockGuard {
                manager: self.clone(),
                keys,
            });
        }
        let mut active = self.active.lock();
        if keys
            .iter()
            .any(|k| active.iter().any(|held| Self::paths_overlap(k, held)))
        {
            return None;
        }
        active.extend(keys.iter().cloned());
        Some(StrmDirLockGuard {
            manager: self.clone(),
            keys,
        })
    }

    pub(super) async fn lock_dirs_cancellable(
        &self,
        dirs: &[PathBuf],
        ctrl: Option<&JobControl>,
    ) -> Result<StrmDirLockGuard> {
        let keys = Self::canonical_lock_keys(dirs);
        if keys.is_empty() {
            if let Some(c) = ctrl {
                if c.is_cancelled() {
                    bail!("任务已取消");
                }
            }
            return Ok(StrmDirLockGuard {
                manager: self.clone(),
                keys,
            });
        }
        loop {
            if let Some(c) = ctrl {
                if c.is_cancelled() {
                    bail!("任务已取消");
                }
            }
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let mut active = self.active.lock();
                if !keys
                    .iter()
                    .any(|k| active.iter().any(|held| Self::paths_overlap(k, held)))
                {
                    active.extend(keys.iter().cloned());
                    return Ok(StrmDirLockGuard {
                        manager: self.clone(),
                        keys,
                    });
                }
            }
            if let Some(c) = ctrl {
                tokio::select! {
                    biased;
                    _ = c.cancelled() => bail!("任务已取消"),
                    _ = notified => {}
                }
            } else {
                notified.await;
            }
        }
    }
}

impl SyncCoordinator {
    /// Per-drive SQLite state lock (innermost lock).
    /// Lock ordering invariant (strict 4-lock hierarchy):
    ///   1. `drive_maintenance_locks` OR `drive_incremental_locks` (never nested with each other)
    ///   2. `strm_dir_locks` (multiple dirs always acquired in sorted lexicographical order)
    ///   3. `drive_locks` (ALWAYS innermost — never acquire any other lock while holding `drive_locks`)
    pub(crate) fn lock_for_drive(&self, drive_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.drive_locks.lock();
        map.entry(drive_id.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    fn normalize_strm_dir_key_with_options(
        dir: &Path,
        is_windows: bool,
        case_insensitive: bool,
    ) -> String {
        let raw_trimmed = dir.to_string_lossy().trim().to_string();
        if raw_trimmed.is_empty() {
            return String::new();
        }
        let explicit_unc = crate::path_utils::has_windows_unc_device_prefix(&raw_trimmed)
            || raw_trimmed.starts_with(r"\\");
        let stripped = crate::path_utils::strip_windows_verbatim_prefix_str(&raw_trimmed);
        let s = stripped.replace('\\', "/");

        fn normalize_comps(rest: &str, is_rooted: bool) -> Vec<&str> {
            let mut comps: Vec<&str> = Vec::new();
            for seg in rest.split('/') {
                if seg.is_empty() || seg == "." {
                    continue;
                }
                if seg == ".." {
                    if let Some(&last) = comps.last() {
                        if last != ".." {
                            comps.pop();
                            continue;
                        }
                    }
                    if !is_rooted {
                        comps.push("..");
                    }
                } else {
                    comps.push(seg);
                }
            }
            comps
        }

        let mut normalized = match crate::path_utils::classify_slash_path_root(&s) {
            crate::path_utils::SlashPathRoot::Unc { root, rest, .. }
                if is_windows || explicit_unc =>
            {
                let comps = normalize_comps(rest, true);
                if comps.is_empty() {
                    root.to_string()
                } else {
                    format!("{}/{}", root, comps.join("/"))
                }
            }
            crate::path_utils::SlashPathRoot::Unc { .. } => {
                let comps = normalize_comps(s.trim_start_matches('/'), true);
                if comps.is_empty() {
                    "/".to_string()
                } else {
                    format!("/{}", comps.join("/"))
                }
            }
            crate::path_utils::SlashPathRoot::Posix { rest } => {
                let comps = normalize_comps(rest, true);
                if comps.is_empty() {
                    "/".to_string()
                } else {
                    format!("/{}", comps.join("/"))
                }
            }
            crate::path_utils::SlashPathRoot::WindowsDrive { drive, rest } => {
                let comps = normalize_comps(rest, true);
                if comps.is_empty() {
                    format!("{}/", drive)
                } else {
                    format!("{}/{}", drive, comps.join("/"))
                }
            }
            crate::path_utils::SlashPathRoot::WindowsDriveRelative { drive, rest } => {
                let comps = normalize_comps(rest, false);
                if comps.is_empty() {
                    drive.to_string()
                } else {
                    format!("{}{}", drive, comps.join("/"))
                }
            }
            crate::path_utils::SlashPathRoot::Relative { rest } => {
                let comps = normalize_comps(rest, false);
                if comps.is_empty() {
                    ".".to_string()
                } else {
                    comps.join("/")
                }
            }
        };

        if case_insensitive {
            normalized = normalized.to_lowercase();
        }
        normalized
    }

    #[cfg(test)]
    pub(super) fn normalize_strm_dir_key_for_platform(dir: &Path, is_windows: bool) -> String {
        Self::normalize_strm_dir_key_with_options(dir, is_windows, is_windows)
    }

    pub(super) fn normalize_strm_dir_key(dir: &Path) -> String {
        Self::normalize_strm_dir_key_with_options(
            dir,
            cfg!(windows),
            cfg!(any(windows, target_os = "macos")),
        )
    }

    /// Collects all effective local STRM root directories for a task, including `task.strm_output_dir`
    /// and every `folder_mappings[*].strm_sub_dir` resolved via `resolve_mapping_strm_root`
    /// (covering absolute `strm_sub_dir` overrides).
    pub(crate) fn collect_task_strm_roots(task: &SyncTask) -> Vec<PathBuf> {
        let base_strm_root = PathBuf::from(&task.strm_output_dir);
        let mut roots = Vec::new();
        if !task.strm_output_dir.trim().is_empty() {
            roots.push(base_strm_root.clone());
        }
        for m in task.effective_mappings() {
            let m_root = Self::resolve_mapping_strm_root(&base_strm_root, &m.strm_sub_dir);
            if !m_root.as_os_str().is_empty() {
                roots.push(m_root);
            }
        }
        roots
    }

    /// Acquires `strm_dir_locks` for a single output directory (serializing overlapping parent/child
    /// subtrees) with cooperative `JobControl` cancellation.
    /// Lock ordering invariant: ALWAYS acquire `strm_dir_locks` BEFORE `drive_locks`, and AFTER
    /// `drive_maintenance_locks` / `drive_incremental_locks`.
    #[cfg(test)]
    pub(super) async fn lock_for_strm_dir_cancellable(
        &self,
        dir: &Path,
        ctrl: Option<&JobControl>,
    ) -> Result<StrmDirLockGuard> {
        self.strm_dir_locks
            .lock_dirs_cancellable(&[dir.to_path_buf()], ctrl)
            .await
    }

    #[cfg(test)]
    pub(super) fn try_lock_strm_dir(&self, dir: &Path) -> Option<StrmDirLockGuard> {
        self.strm_dir_locks.try_lock_dirs(&[dir.to_path_buf()])
    }

    /// Non-blocking attempt to atomically acquire `strm_dir_locks` for a set of output directories.
    /// Used by ready-first incremental scheduling to apply uncontended tasks immediately without
    /// waiting on unrelated locked tasks.
    pub(super) fn try_lock_for_strm_dirs(&self, dirs: &[PathBuf]) -> Option<StrmDirLockGuard> {
        self.strm_dir_locks.try_lock_dirs(dirs)
    }

    /// Atomically acquires `strm_dir_locks` for a set of output directories (deduplicated,
    /// parent-collapsed, and overlap-checked against active parent/child locks) with cooperative
    /// `JobControl` cancellation.
    pub(crate) async fn lock_for_strm_dirs_cancellable(
        &self,
        dirs: &[PathBuf],
        ctrl: Option<&JobControl>,
    ) -> Result<StrmDirLockGuard> {
        self.strm_dir_locks.lock_dirs_cancellable(dirs, ctrl).await
    }

    /// Non-cancellable acquisition of `strm_dir_locks` for already-committed post-commit work
    /// so local deletes, STRM creates, and delete-ledger updates are never dropped mid-apply.
    pub(super) async fn lock_for_strm_dirs(&self, dirs: &[PathBuf]) -> StrmDirLockGuard {
        self.strm_dir_locks
            .lock_dirs_cancellable(dirs, None)
            .await
            .expect("uncancellable strm_dir_locks acquisition cannot fail")
    }

    /// Per-drive maintenance lock serializing heavy full-tree pulls and cloud dedupe runs
    /// without blocking `drive_locks` for real-time webhooks or incremental syncs.
    /// Lock ordering invariant: ALWAYS acquire `drive_maintenance_locks` BEFORE `drive_locks`,
    /// and NEVER nest `drive_maintenance_locks` with `drive_incremental_locks`.
    pub(crate) fn maintenance_lock_for_drive(&self, drive_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.drive_maintenance_locks.lock();
        map.entry(drive_id.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    /// Per-drive incremental lock serializing overlapping incremental sync runs (e.g. bursty
    /// Google Push webhooks during an unlocked Rclone barrier wait) so they do not duplicate
    /// the same `[T0 -> T1]` fetch/notify cycle, while keeping `drive_locks` free for other
    /// drive operations.
    /// Lock ordering invariant: ALWAYS acquire `drive_incremental_locks` BEFORE `drive_locks`,
    /// and NEVER nest `drive_incremental_locks` with `drive_maintenance_locks`.
    pub(super) fn incremental_lock_for_drive(&self, drive_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.drive_incremental_locks.lock();
        map.entry(drive_id.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }
}
