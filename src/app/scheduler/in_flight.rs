use parking_lot::Mutex;
use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;

#[derive(Clone, Default)]
pub(crate) struct InFlightJobTracker {
    pub(crate) active: Arc<Mutex<HashSet<String>>>,
}

struct InFlightJobGuard {
    active: Arc<Mutex<HashSet<String>>>,
    key: String,
}

impl Drop for InFlightJobGuard {
    fn drop(&mut self) {
        self.active.lock().remove(&self.key);
    }
}

impl InFlightJobTracker {
    fn try_acquire(&self, key: &str) -> Option<InFlightJobGuard> {
        let mut active = self.active.lock();
        if active.contains(key) {
            return None;
        }
        let owned = key.to_owned();
        active.insert(owned.clone());
        Some(InFlightJobGuard {
            active: Arc::clone(&self.active),
            key: owned,
        })
    }

    #[cfg(test)]
    pub(crate) fn spawn_if_idle<K, F>(&self, key: K, fut: F) -> bool
    where
        K: AsRef<str>,
        F: Future<Output = ()> + Send + 'static,
    {
        let Some(guard) = self.try_acquire(key.as_ref()) else {
            return false;
        };
        tokio::spawn(async move {
            let _guard = guard;
            fut.await;
        });
        true
    }

    pub(crate) fn spawn_if_idle_on<K, F>(
        &self,
        key: K,
        tasks: &mut tokio::task::JoinSet<()>,
        fut: F,
    ) -> bool
    where
        K: AsRef<str>,
        F: Future<Output = ()> + Send + 'static,
    {
        let Some(guard) = self.try_acquire(key.as_ref()) else {
            return false;
        };
        tasks.spawn(async move {
            let _guard = guard;
            fut.await;
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::InFlightJobTracker;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::Notify;

    #[tokio::test]
    async fn spawn_if_idle_on_deduplicates_allows_distinct_keys_and_releases_on_abort_or_panic() {
        let tracker = InFlightJobTracker::default();
        let mut tasks = tokio::task::JoinSet::new();

        let started_a = Arc::new(Notify::new());
        let release_a = Arc::new(Notify::new());
        let runs = Arc::new(AtomicUsize::new(0));

        let started_a_c = Arc::clone(&started_a);
        let release_a_c = Arc::clone(&release_a);
        let runs_c = Arc::clone(&runs);
        assert!(tracker.spawn_if_idle_on("job:a", &mut tasks, async move {
            runs_c.fetch_add(1, Ordering::SeqCst);
            started_a_c.notify_one();
            release_a_c.notified().await;
        }));
        tokio::time::timeout(Duration::from_secs(2), started_a.notified())
            .await
            .expect("job:a should start");

        // Duplicate key is rejected while in flight, while a distinct key runs concurrently.
        assert!(!tracker.spawn_if_idle_on("job:a", &mut tasks, async {}));

        let done_b = Arc::new(Notify::new());
        let done_b_c = Arc::clone(&done_b);
        assert!(tracker.spawn_if_idle_on("job:b", &mut tasks, async move {
            done_b_c.notify_one();
        }));
        tokio::time::timeout(Duration::from_secs(2), done_b.notified())
            .await
            .expect("distinct key job:b should run concurrently");

        // Aborting the JoinSet releases the held key via InFlightJobGuard::drop.
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
        assert!(tracker.active.lock().is_empty());
        assert_eq!(runs.load(Ordering::SeqCst), 1);

        // Panicking task also releases its key cleanly.
        assert!(tracker.spawn_if_idle_on("job:a", &mut tasks, async {
            panic!("boom");
        }));
        let join_res = tasks.join_next().await.expect("panic task result");
        assert!(join_res.is_err());
        assert!(tracker.active.lock().is_empty());

        // Subsequent dispatch succeeds once cleaned up.
        assert!(tracker.spawn_if_idle_on("job:a", &mut tasks, async {}));
        let ok_res = tasks.join_next().await.expect("retry task result");
        assert!(ok_res.is_ok());
        assert!(tracker.active.lock().is_empty());
    }
}
