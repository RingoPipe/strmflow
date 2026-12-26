mod cleanup;
mod register;
mod stop;

use parking_lot::Mutex;
use std::collections::HashSet;
use std::sync::OnceLock;

pub(crate) use cleanup::stop_cleared_watch_targets;
pub(super) use register::register_drive_watch;
pub(super) use stop::stop_drive_watch;

static IN_FLIGHT_WATCH_MUTATIONS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn watch_mutation_registry() -> &'static Mutex<HashSet<String>> {
    IN_FLIGHT_WATCH_MUTATIONS.get_or_init(|| Mutex::new(HashSet::new()))
}

pub(super) struct WatchMutationGuard {
    drive_id: String,
}

impl WatchMutationGuard {
    pub(super) fn try_acquire(drive_id: &str) -> Option<Self> {
        let mut set = watch_mutation_registry().lock();
        if !set.insert(drive_id.to_string()) {
            return None;
        }
        Some(Self {
            drive_id: drive_id.to_string(),
        })
    }
}

impl Drop for WatchMutationGuard {
    fn drop(&mut self) {
        watch_mutation_registry().lock().remove(&self.drive_id);
    }
}

#[cfg(test)]
pub(in crate::api::drives) fn try_acquire_watch_mutation_for_test(
    drive_id: &str,
) -> Option<WatchMutationGuard> {
    WatchMutationGuard::try_acquire(drive_id)
}
