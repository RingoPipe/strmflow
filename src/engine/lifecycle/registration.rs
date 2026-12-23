use super::guards::{ActiveJobGuard, ShutdownControlGuard};
use crate::engine::{wait_for_shutdown, SyncCoordinator};
use crate::job_control::JobControl;
use crate::models::ActiveJob;
use chrono::Utc;
use std::sync::Arc;
use uuid::Uuid;

impl SyncCoordinator {
    fn build_active_job(
        kind: &str,
        target_id: &str,
        target_name: &str,
        action_label: &str,
        phase: &str,
    ) -> (String, ActiveJob, Arc<JobControl>) {
        let id = Uuid::new_v4().to_string();
        let can_pause = matches!(
            kind,
            "tree_pull" | "sa_provision" | "sa_cleanup" | "workflow"
        );
        let can_cancel = matches!(
            kind,
            "tree_pull"
                | "task_sync"
                | "drive_dedupe"
                | "drive_inc"
                | "sa_provision"
                | "sa_cleanup"
                | "workflow"
                | "approval_execute"
        );
        let job = ActiveJob {
            id: id.clone(),
            kind: kind.to_string(),
            target_id: target_id.to_string(),
            target_name: target_name.to_string(),
            action_label: action_label.to_string(),
            phase: phase.to_string(),
            processed: 0,
            total: None,
            started_at: Utc::now(),
            elapsed_seconds: 0,
            state: "running".to_string(),
            can_pause,
            can_cancel,
        };
        let control = Arc::new(JobControl::new());
        (id, job, control)
    }

    fn link_job_control_to_shutdown(
        &self,
        control: &Arc<JobControl>,
    ) -> Option<tokio::task::JoinHandle<()>> {
        if self.is_shutting_down() {
            control.cancel();
            return None;
        }
        let handle = tokio::runtime::Handle::try_current().ok()?;
        let mut rx = self.shutdown_rx();
        let ctrl_bg = Arc::clone(control);
        Some(handle.spawn(async move {
            wait_for_shutdown(&mut rx).await;
            ctrl_bg.cancel();
        }))
    }

    pub fn begin_job(
        &self,
        kind: &str,
        target_id: &str,
        target_name: &str,
        action_label: &str,
        phase: &str,
    ) -> ActiveJobGuard {
        let (id, mut job, control) =
            Self::build_active_job(kind, target_id, target_name, action_label, phase);
        let shutting_down = self.is_shutting_down();
        if shutting_down {
            job.state = "cancelling".to_string();
            job.phase = "正在安全停止...".to_string();
            control.cancel();
        }
        {
            let mut state = self.active_jobs.lock();
            state.jobs.push(job);
            state.controls.insert(id.clone(), control.clone());
        }
        let shutdown_watcher = if shutting_down {
            None
        } else {
            self.link_job_control_to_shutdown(&control)
        };
        crate::metrics::inc_active_job(kind);
        ActiveJobGuard::new(
            id,
            kind.to_string(),
            self.active_jobs.clone(),
            control,
            self.drain_notify.clone(),
            shutdown_watcher,
        )
    }

    /// Atomically checks shutdown state and `(kind, target_id)` uniqueness under
    /// `self.active_jobs.lock()` before inserting a new `ActiveJob` and `JobControl`.
    pub fn try_begin_unique_job(
        &self,
        kind: &str,
        target_id: &str,
        target_name: &str,
        action_label: &str,
        phase: &str,
    ) -> Option<ActiveJobGuard> {
        let (id, job, control) =
            Self::build_active_job(kind, target_id, target_name, action_label, phase);
        {
            let mut state = self.active_jobs.lock();
            if self.is_shutting_down()
                || state
                    .jobs
                    .iter()
                    .any(|j| j.kind == kind && j.target_id == target_id)
            {
                return None;
            }
            state.jobs.push(job);
            state.controls.insert(id.clone(), control.clone());
        }
        let shutdown_watcher = self.link_job_control_to_shutdown(&control);
        crate::metrics::inc_active_job(kind);
        Some(ActiveJobGuard::new(
            id,
            kind.to_string(),
            self.active_jobs.clone(),
            control,
            self.drain_notify.clone(),
            shutdown_watcher,
        ))
    }

    /// Creates a `JobControl` automatically cancelled when the coordinator's `shutdown_rx`
    /// transitions to `true`, without registering an `ActiveJob` banner in `/api/jobs/active`.
    pub fn shutdown_linked_control(&self) -> ShutdownControlGuard {
        let control = Arc::new(JobControl::new());
        if self.is_shutting_down() {
            control.cancel();
            return ShutdownControlGuard::new(control, None);
        }
        let mut rx = self.shutdown_rx();
        let ctrl_bg = Arc::clone(&control);
        let watcher = tokio::spawn(async move {
            wait_for_shutdown(&mut rx).await;
            ctrl_bg.cancel();
        });
        ShutdownControlGuard::new(control, Some(watcher))
    }
}
