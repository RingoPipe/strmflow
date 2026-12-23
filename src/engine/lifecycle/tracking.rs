use crate::engine::SyncCoordinator;
use crate::models::{ActiveJob, TaskRunJobOutcome};
use chrono::Utc;

const MAX_TASK_RUN_OUTCOMES: usize = 64;

impl SyncCoordinator {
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
