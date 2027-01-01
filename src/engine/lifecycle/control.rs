use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use anyhow::{anyhow, bail, Result};
use std::sync::Arc;
use std::time::Duration;

impl SyncCoordinator {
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
        let deadline = tokio::time::Instant::now().checked_add(timeout);
        loop {
            let mut pending = std::mem::take(&mut *self.background_tasks.lock());
            if pending.is_empty() {
                return true;
            }
            let remaining = deadline
                .map(|d| d.saturating_duration_since(tokio::time::Instant::now()))
                .unwrap_or(timeout);
            if !crate::metrics::drain_join_set(&mut pending, remaining, "background", Some(self))
                .await
            {
                return false;
            }
        }
    }
}
