use crate::job_control::JobControl;
use crate::models::{ActiveJob, TaskRunJobOutcome};
use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

#[derive(Default)]
pub(in crate::engine) struct ActiveJobsState {
    pub(in crate::engine) jobs: Vec<ActiveJob>,
    pub(in crate::engine) controls: HashMap<String, Arc<JobControl>>,
    pub(in crate::engine) task_run_outcomes: HashMap<String, TaskRunJobOutcome>,
    pub(in crate::engine) task_run_outcome_order: VecDeque<String>,
}

pub struct ActiveJobGuard {
    id: String,
    kind: String,
    state: Arc<Mutex<ActiveJobsState>>,
    control: Arc<JobControl>,
    drain_notify: Arc<tokio::sync::Notify>,
    shutdown_watcher: Option<tokio::task::JoinHandle<()>>,
}

impl ActiveJobGuard {
    pub(super) fn new(
        id: String,
        kind: String,
        state: Arc<Mutex<ActiveJobsState>>,
        control: Arc<JobControl>,
        drain_notify: Arc<tokio::sync::Notify>,
        shutdown_watcher: Option<tokio::task::JoinHandle<()>>,
    ) -> Self {
        Self {
            id,
            kind,
            state,
            control,
            drain_notify,
            shutdown_watcher,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn control(&self) -> Arc<JobControl> {
        self.control.clone()
    }
}

impl Drop for ActiveJobGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.shutdown_watcher.take() {
            handle.abort();
        }
        self.control.cancel();
        {
            let mut state = self.state.lock();
            state.jobs.retain(|j| j.id != self.id);
            state.controls.remove(&self.id);
        }
        self.drain_notify.notify_waiters();
        crate::metrics::dec_active_job(&self.kind);
    }
}

pub struct ShutdownControlGuard {
    control: Arc<JobControl>,
    watcher: Option<tokio::task::JoinHandle<()>>,
}

impl ShutdownControlGuard {
    pub(super) fn new(
        control: Arc<JobControl>,
        watcher: Option<tokio::task::JoinHandle<()>>,
    ) -> Self {
        Self { control, watcher }
    }

    pub fn control(&self) -> &JobControl {
        &self.control
    }

    pub fn control_arc(&self) -> Arc<JobControl> {
        Arc::clone(&self.control)
    }
}

impl Drop for ShutdownControlGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.watcher.take() {
            handle.abort();
        }
    }
}
