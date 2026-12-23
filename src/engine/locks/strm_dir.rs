use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use anyhow::{bail, Result};
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::Arc;

/// Path-prefix-aware async directory lock manager for `strm_dir_locks`.
///
/// Acquires an entire set of normalized directory paths atomically (eliminating AB-BA deadlocks
/// across multi-root tasks), serializes overlapping parent/child subtrees (e.g. `/Media/strm` vs
/// `/Media/strm/sub`), allows disjoint sibling paths (e.g. `/Media/strm` vs `/Media/strm2`) to
/// execute concurrently, and supports cooperative `JobControl` cancellation.
#[derive(Clone, Default)]
pub(in crate::engine) struct StrmDirLockManager {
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
    pub(in crate::engine) fn new() -> Self {
        Self {
            active: Arc::new(Mutex::new(Vec::new())),
            notify: Arc::new(tokio::sync::Notify::new()),
        }
    }

    pub(in crate::engine) fn paths_overlap(a: &str, b: &str) -> bool {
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

    pub(in crate::engine) fn canonical_lock_keys(dirs: &[PathBuf]) -> Vec<String> {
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

    pub(in crate::engine) fn try_lock_dirs(&self, dirs: &[PathBuf]) -> Option<StrmDirLockGuard> {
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

    pub(in crate::engine) async fn lock_dirs_cancellable(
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
