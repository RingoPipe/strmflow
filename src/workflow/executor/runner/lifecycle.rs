use super::super::records::{build_running_record, checkpoint_run_record};
use super::run_loop::RunLoop;

impl<'a> RunLoop<'a> {
    pub(super) async fn checkpoint(&self, prune_history: bool) {
        let duration_ms = if prune_history {
            0
        } else {
            self.t0.elapsed().as_millis()
        };
        let record = build_running_record(
            self.wf,
            self.run_id,
            self.trigger_source,
            self.started_at,
            duration_ms,
            &self.state.ordered_runs,
        );
        checkpoint_run_record(self.coord, &record, prune_history).await;
    }

    pub(super) fn update_active_progress(&self) {
        if !self.active_labels.is_empty() {
            let mut labels: Vec<&str> = self.active_labels.values().map(String::as_str).collect();
            labels.sort_unstable();
            self.coord.update_job_progress(
                self.job_id,
                format!("正在执行：{}", labels.join(" / ")),
                self.state.completed_reachable,
                Some(self.total_reachable),
            );
        }
    }

    pub(super) async fn wait_while_paused(&mut self) -> bool {
        self.coord.update_job_progress(
            self.job_id,
            "工作流已暂停",
            self.state.completed_reachable,
            Some(self.total_reachable),
        );
        if self.join_set.is_empty() {
            return self.ctrl.wait_if_paused_or_cancelled().await;
        }
        tokio::select! {
            biased;
            cancelled = self.ctrl.wait_if_paused_or_cancelled() => cancelled,
            Some(join_res) = self.join_set.join_next_with_id() => {
                self.handle_join_and_checkpoint(join_res).await;
                false
            }
        }
    }

    pub(super) async fn wait_next_event(&mut self) -> bool {
        tokio::select! {
            biased;
            _ = self.ctrl.cancelled() => true,
            Some(join_res) = self.join_set.join_next_with_id() => {
                self.handle_join_and_checkpoint(join_res).await;
                self.update_active_progress();
                false
            }
        }
    }

    pub(super) async fn drain_cancelled_tasks(&mut self) {
        while let Some(join_res) = self.join_set.join_next_with_id().await {
            self.handle_join_and_checkpoint(join_res).await;
        }
    }
}
