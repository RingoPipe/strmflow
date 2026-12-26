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
        if a.is_empty() || b.is_empty() {
            return false;
        }
        if a == b {
            return true;
        }
        let is_drive_prefix = |s: &str| -> bool {
            let bytes = s.as_bytes();
            bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
        };
        let is_ancestor = |parent: &str, child: &str| -> bool {
            if parent == "/" {
                child.starts_with('/')
            } else if parent == "." {
                !child.starts_with('/')
                    && !is_drive_prefix(child)
                    && child != ".."
                    && !child.starts_with("../")
            } else if parent.len() == 2 && is_drive_prefix(parent) {
                child.len() > 2
                    && child.starts_with(parent)
                    && child.as_bytes()[2] != b'/'
                    && &child[2..] != ".."
                    && !child[2..].starts_with("../")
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn paths_overlap_handles_roots_siblings_unc_and_relative_paths() {
        assert!(StrmDirLockManager::paths_overlap("/media/a", "/media/a"));
        assert!(StrmDirLockManager::paths_overlap("/", "/media"));
        assert!(StrmDirLockManager::paths_overlap("/media", "/"));
        assert!(StrmDirLockManager::paths_overlap("c:/", "c:/media"));
        assert!(StrmDirLockManager::paths_overlap(
            "/media/strm",
            "/media/strm/sub"
        ));
        assert!(StrmDirLockManager::paths_overlap(
            "/media/strm/sub",
            "/media/strm"
        ));
        assert!(!StrmDirLockManager::paths_overlap(
            "/media/strm",
            "/media/strm2"
        ));
        assert!(StrmDirLockManager::paths_overlap(
            "//server/share",
            "//server/share/movies"
        ));
        assert!(!StrmDirLockManager::paths_overlap(
            "//server/share",
            "//server/share2"
        ));
        assert!(StrmDirLockManager::paths_overlap("rel/a", "rel/a/b"));
        assert!(!StrmDirLockManager::paths_overlap("rel/a", "rel/ab"));
        assert!(StrmDirLockManager::paths_overlap(".", "rel/a"));
        assert!(StrmDirLockManager::paths_overlap("rel/a", "."));
        assert!(!StrmDirLockManager::paths_overlap(".", ".."));
        assert!(!StrmDirLockManager::paths_overlap(".", "../escape"));
        assert!(!StrmDirLockManager::paths_overlap(".", "/media/a"));
        assert!(!StrmDirLockManager::paths_overlap(".", "c:/media"));
        assert!(StrmDirLockManager::paths_overlap("c:", "c:foo"));
        assert!(StrmDirLockManager::paths_overlap("c:foo", "c:"));
        assert!(!StrmDirLockManager::paths_overlap("c:", "c:/foo"));
        assert!(!StrmDirLockManager::paths_overlap("c:", "c:.."));
        assert!(!StrmDirLockManager::paths_overlap("c:", "c:../foo"));
        assert!(!StrmDirLockManager::paths_overlap("", "/media/a"));
        assert!(!StrmDirLockManager::paths_overlap("/media/a", ""));
        assert!(!StrmDirLockManager::paths_overlap("", ""));
    }

    #[test]
    fn canonical_lock_keys_dedups_filters_empty_and_collapses_descendants() {
        let keys = StrmDirLockManager::canonical_lock_keys(&[
            PathBuf::from("   "),
            PathBuf::from("/media/strm/tv/season1"),
            PathBuf::from("/media/strm2"),
            PathBuf::from("/media/strm"),
            PathBuf::from("/media/strm/movies"),
            PathBuf::from("/media/strm2"),
        ]);
        assert_eq!(keys, vec!["/media/strm", "/media/strm2"]);
    }

    #[test]
    fn try_lock_dirs_is_atomic_on_partial_overlap_and_releases_on_drop() {
        let mgr = StrmDirLockManager::new();

        let _empty_guard = mgr
            .try_lock_dirs(&[])
            .expect("empty dir list should acquire no-op guard");

        let g1 = mgr
            .try_lock_dirs(&[PathBuf::from("/media/a")])
            .expect("initial lock should succeed");

        assert!(
            mgr.try_lock_dirs(&[PathBuf::from("/media/b"), PathBuf::from("/media/a/sub")])
                .is_none(),
            "overlapping multi-root attempt must fail atomically"
        );

        let g2 = mgr
            .try_lock_dirs(&[PathBuf::from("/media/b")])
            .expect("failed multi-root attempt must not leave /media/b locked");
        drop(g1);
        drop(g2);

        let _g3 = mgr
            .try_lock_dirs(&[PathBuf::from("/media/a/sub"), PathBuf::from("/media/b")])
            .expect("locks must be reusable after guards drop");
    }

    #[tokio::test]
    async fn lock_dirs_cancellable_handles_empty_cancel_wait_and_wakeup() {
        let mgr = StrmDirLockManager::new();

        let pre_cancelled = JobControl::new();
        pre_cancelled.cancel();
        let err = mgr
            .lock_dirs_cancellable(&[], Some(&pre_cancelled))
            .await
            .err()
            .expect("pre-cancelled empty dir lock must fail");
        assert!(err.to_string().contains("任务已取消"));

        let held = mgr
            .lock_dirs_cancellable(&[PathBuf::from("/media/root")], None)
            .await
            .expect("initial parent lock should succeed");

        let ctrl = Arc::new(JobControl::new());
        let trigger = ctrl.clone();
        let mgr_cancel = mgr.clone();
        let waiter_ctrl = ctrl.clone();
        let cancel_waiter = tokio::spawn(async move {
            mgr_cancel
                .lock_dirs_cancellable(
                    &[PathBuf::from("/media/root/child")],
                    Some(waiter_ctrl.as_ref()),
                )
                .await
        });
        tokio::time::sleep(Duration::from_millis(10)).await;
        trigger.cancel();
        let err = cancel_waiter
            .await
            .expect("cancel waiter should join")
            .err()
            .expect("contended dir lock must abort on cancellation");
        assert!(err.to_string().contains("任务已取消"));

        let mgr_wait = mgr.clone();
        let wakeup_waiter = tokio::spawn(async move {
            mgr_wait
                .lock_dirs_cancellable(&[PathBuf::from("/media/root/child")], None)
                .await
        });
        tokio::time::sleep(Duration::from_millis(10)).await;
        drop(held);
        let _acquired = wakeup_waiter
            .await
            .expect("wakeup waiter should join")
            .expect("child lock should acquire once parent guard drops");
    }

    #[tokio::test]
    async fn lock_dirs_cancellable_avoids_abba_deadlock_across_overlapping_multi_root_sets() {
        let mgr = StrmDirLockManager::new();
        let barrier = Arc::new(tokio::sync::Barrier::new(4));
        let sets = [
            vec![PathBuf::from("/media/a"), PathBuf::from("/media/b/sub")],
            vec![PathBuf::from("/media/b"), PathBuf::from("/media/a/sub")],
            vec![PathBuf::from("/media/b/sub"), PathBuf::from("/media/c")],
            vec![PathBuf::from("/media/c/sub"), PathBuf::from("/media/a")],
        ];

        let mut handles = Vec::with_capacity(sets.len());
        for dirs in sets {
            let m = mgr.clone();
            let b = Arc::clone(&barrier);
            handles.push(tokio::spawn(async move {
                b.wait().await;
                for _ in 0..8 {
                    let guard = m
                        .lock_dirs_cancellable(&dirs, None)
                        .await
                        .expect("multi-root lock acquisition should succeed");
                    tokio::task::consume_budget().await;
                    drop(guard);
                }
            }));
        }

        for h in handles {
            tokio::time::timeout(Duration::from_millis(600), h)
                .await
                .expect("concurrent multi-root locks must not deadlock")
                .expect("worker task should not panic");
        }
        assert!(mgr.active.lock().is_empty());
    }
}
