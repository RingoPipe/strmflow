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
    fn try_acquire(&self, key: impl Into<String>) -> Option<InFlightJobGuard> {
        let key = key.into();
        let mut active = self.active.lock();
        if active.insert(key.clone()) {
            Some(InFlightJobGuard {
                active: Arc::clone(&self.active),
                key,
            })
        } else {
            None
        }
    }

    #[cfg(test)]
    pub(crate) fn spawn_if_idle<F>(&self, key: impl Into<String>, fut: F) -> bool
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let Some(guard) = self.try_acquire(key) else {
            return false;
        };
        tokio::spawn(async move {
            let _guard = guard;
            fut.await;
        });
        true
    }

    pub(crate) fn spawn_if_idle_on<F>(
        &self,
        key: impl Into<String>,
        tasks: &mut tokio::task::JoinSet<()>,
        fut: F,
    ) -> bool
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let Some(guard) = self.try_acquire(key) else {
            return false;
        };
        tasks.spawn(async move {
            let _guard = guard;
            fut.await;
        });
        true
    }
}
