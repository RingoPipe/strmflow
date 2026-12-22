use super::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

const MAX_TASK_RUN_OUTCOMES: usize = 64;

#[derive(Default)]
pub(super) struct ActiveJobsState {
    pub(super) jobs: Vec<ActiveJob>,
    pub(super) controls: HashMap<String, Arc<JobControl>>,
    pub(super) task_run_outcomes: HashMap<String, TaskRunJobOutcome>,
    pub(super) task_run_outcome_order: VecDeque<String>,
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
            super::wait_for_shutdown(&mut rx).await;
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
        ActiveJobGuard {
            id,
            kind: kind.to_string(),
            state: self.active_jobs.clone(),
            control,
            drain_notify: self.drain_notify.clone(),
            shutdown_watcher,
        }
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
        Some(ActiveJobGuard {
            id,
            kind: kind.to_string(),
            state: self.active_jobs.clone(),
            control,
            drain_notify: self.drain_notify.clone(),
            shutdown_watcher,
        })
    }

    /// Creates a `JobControl` automatically cancelled when the coordinator's `shutdown_rx`
    /// transitions to `true`, without registering an `ActiveJob` banner in `/api/jobs/active`.
    pub fn shutdown_linked_control(&self) -> ShutdownControlGuard {
        let control = Arc::new(JobControl::new());
        if self.is_shutting_down() {
            control.cancel();
            return ShutdownControlGuard {
                control,
                watcher: None,
            };
        }
        let mut rx = self.shutdown_rx();
        let ctrl_bg = Arc::clone(&control);
        let watcher = tokio::spawn(async move {
            super::wait_for_shutdown(&mut rx).await;
            ctrl_bg.cancel();
        });
        ShutdownControlGuard {
            control,
            watcher: Some(watcher),
        }
    }

    pub fn update_job_metadata(
        &self,
        job_id: &str,
        target_name: impl Into<String>,
        phase: impl Into<String>,
    ) {
        let target_name_s = target_name.into();
        let phase_s = phase.into();
        let mut state = self.active_jobs.lock();
        if let Some(j) = state.jobs.iter_mut().find(|x| x.id == job_id) {
            j.target_name = target_name_s;
            if j.state != "cancelling" {
                j.phase = phase_s;
            }
        }
    }

    pub fn get_job_control(&self, job_id: &str) -> Option<Arc<JobControl>> {
        self.active_jobs.lock().controls.get(job_id).cloned()
    }

    pub fn pause_job(&self, job_id: &str) -> Result<()> {
        let (ctrl, target_name) = {
            let mut state = self.active_jobs.lock();
            let ctrl = state
                .controls
                .get(job_id)
                .cloned()
                .ok_or_else(|| anyhow!("任务已结束或不存在"))?;
            let job = state
                .jobs
                .iter_mut()
                .find(|j| j.id == job_id)
                .ok_or_else(|| anyhow!("任务已结束或不存在"))?;
            if !job.can_pause {
                bail!("当前任务类型仅支持停止，不支持暂停");
            }
            if job.state == "cancelling" {
                bail!("任务正在停止中");
            }
            job.state = "paused".to_string();
            (ctrl, job.target_name.clone())
        };
        ctrl.pause();
        self.emit_log(
            "INFO",
            "JobControl",
            format!("任务 '{}' 已暂停，点击继续可从当前页断点续拉", target_name),
        );
        Ok(())
    }

    pub fn resume_job(&self, job_id: &str) -> Result<()> {
        let (ctrl, target_name) = {
            let mut state = self.active_jobs.lock();
            let ctrl = state
                .controls
                .get(job_id)
                .cloned()
                .ok_or_else(|| anyhow!("任务已结束或不存在"))?;
            let job = state
                .jobs
                .iter_mut()
                .find(|j| j.id == job_id)
                .ok_or_else(|| anyhow!("任务已结束或不存在"))?;
            if job.state == "cancelling" {
                bail!("任务正在停止中");
            }
            job.state = "running".to_string();
            (ctrl, job.target_name.clone())
        };
        ctrl.resume();
        self.emit_log(
            "INFO",
            "JobControl",
            format!("任务 '{}' 已恢复继续执行", target_name),
        );
        Ok(())
    }

    pub fn cancel_job(&self, job_id: &str) -> Result<()> {
        let (ctrl, target_name) = {
            let mut state = self.active_jobs.lock();
            let ctrl = state
                .controls
                .get(job_id)
                .cloned()
                .ok_or_else(|| anyhow!("任务已结束或不存在"))?;
            let job = state
                .jobs
                .iter_mut()
                .find(|j| j.id == job_id)
                .ok_or_else(|| anyhow!("任务已结束或不存在"))?;
            if !job.can_cancel {
                bail!("当前任务不支持手动停止");
            }
            job.state = "cancelling".to_string();
            job.phase = "正在安全停止...".to_string();
            (ctrl, job.target_name.clone())
        };
        ctrl.cancel();
        self.emit_log(
            "WARN",
            "JobControl",
            format!("已请求安全停止任务 '{}'，等待当前步骤结束...", target_name),
        );
        Ok(())
    }

    pub fn cancel_all_active_jobs(&self) -> usize {
        let controls: Vec<Arc<JobControl>> = {
            let mut state = self.active_jobs.lock();
            for job in state.jobs.iter_mut() {
                job.state = "cancelling".to_string();
                job.phase = "正在安全停止...".to_string();
            }
            state.controls.values().cloned().collect()
        };
        let count = controls.len();
        for ctrl in controls {
            ctrl.cancel();
        }
        count
    }

    pub fn has_active_work(&self) -> bool {
        !self.active_jobs.lock().jobs.is_empty() || !self.running_workflows.lock().is_empty()
    }

    pub async fn wait_for_drain(&self, timeout: Duration) -> bool {
        tokio::time::timeout(timeout, async {
            loop {
                if !self.has_active_work() {
                    return;
                }
                let notified = self.drain_notify.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if !self.has_active_work() {
                    return;
                }
                notified.await;
            }
        })
        .await
        .is_ok()
    }

    pub async fn shutdown_drain(&self, timeout: Duration) -> bool {
        let cancelled = self.cancel_all_active_jobs();
        if cancelled > 0 {
            tracing::info!(
                "Requested cooperative cancellation for {} active job(s) during shutdown",
                cancelled
            );
        }
        self.wait_for_drain(timeout).await
    }

    pub async fn drain_background_tasks(&self, timeout: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let mut pending = std::mem::take(&mut *self.background_tasks.lock());
            if pending.is_empty() {
                return true;
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            let drained = tokio::time::timeout(remaining, async {
                while pending.join_next().await.is_some() {}
            })
            .await
            .is_ok();
            if !drained {
                let rem_count = pending.len();
                tracing::warn!(
                    "Timed out waiting for {} background task(s) to exit; aborting remaining tasks",
                    rem_count
                );
                pending.abort_all();
                while pending.join_next().await.is_some() {}
                return false;
            }
        }
    }

    pub fn update_job_progress(
        &self,
        job_id: &str,
        phase: impl Into<String>,
        processed: usize,
        total: Option<usize>,
    ) {
        let phase_s = phase.into();
        let mut state = self.active_jobs.lock();
        if let Some(j) = state.jobs.iter_mut().find(|x| x.id == job_id) {
            if j.state != "cancelling" {
                j.phase = phase_s;
            }
            j.processed = processed;
            if total.is_some() {
                j.total = total;
            }
        }
    }

    pub fn has_active_job(&self, kind: &str, target_id: &str) -> bool {
        self.active_jobs
            .lock()
            .jobs
            .iter()
            .any(|j| j.kind == kind && j.target_id == target_id)
    }

    pub fn find_active_job_id(&self, kind: &str, target_id: &str) -> Option<String> {
        self.active_jobs
            .lock()
            .jobs
            .iter()
            .find(|j| j.kind == kind && j.target_id == target_id)
            .map(|j| j.id.clone())
    }

    pub fn record_task_run_outcome(&self, outcome: TaskRunJobOutcome) {
        let mut state = self.active_jobs.lock();
        let job_id = outcome.job_id.clone();
        if !state.task_run_outcomes.contains_key(&job_id) {
            state.task_run_outcome_order.push_back(job_id.clone());
        }
        state.task_run_outcomes.insert(job_id, outcome);
        while state.task_run_outcome_order.len() > MAX_TASK_RUN_OUTCOMES {
            if let Some(oldest) = state.task_run_outcome_order.pop_front() {
                state.task_run_outcomes.remove(&oldest);
            }
        }
    }

    pub fn get_task_run_outcome(&self, job_id: &str) -> Option<TaskRunJobOutcome> {
        let state = self.active_jobs.lock();
        if let Some(done) = state.task_run_outcomes.get(job_id) {
            return Some(done.clone());
        }
        state
            .jobs
            .iter()
            .find(|j| j.id == job_id && j.kind == "task_sync")
            .map(|j| TaskRunJobOutcome {
                job_id: j.id.clone(),
                task_id: j.target_id.clone(),
                task_name: j.target_name.clone(),
                status: "running".to_string(),
                stats: None,
                error: None,
                finished_at: None,
            })
    }

    pub fn list_active_jobs(&self) -> Vec<ActiveJob> {
        let now = Utc::now();
        let state = self.active_jobs.lock();
        state
            .jobs
            .iter()
            .cloned()
            .map(|mut j| {
                if let Some(ctrl) = state.controls.get(&j.id) {
                    j.elapsed_seconds = ctrl.elapsed_seconds();
                } else {
                    j.elapsed_seconds = (now - j.started_at).num_seconds().max(0) as u64;
                }
                j
            })
            .collect()
    }
}
