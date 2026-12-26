use super::run_loop::{NodeJoinResult, RunLoop};
use crate::models::WorkflowNodeRun;
use crate::workflow::nodes::{execute_single_node, NodeExecResult};
use std::sync::Arc;
use std::time::Instant;

impl<'a> RunLoop<'a> {
    pub(super) fn handle_join_result(&mut self, join_res: NodeJoinResult) {
        match join_res {
            Ok((task_id, (nid, res, policy))) => {
                self.inflight_tasks.remove(&task_id);
                self.active_labels.remove(&nid);
                self.state
                    .apply_node_result(res, policy, &self.graph.outgoing);
            }
            Err(join_err) => {
                let task_id = join_err.id();
                if let Some((node, started)) = self.inflight_tasks.remove(&task_id) {
                    self.active_labels.remove(&node.id);
                    let (status, summary, error) =
                        if join_err.is_cancelled() && self.ctrl.is_cancelled() {
                            (
                                "cancelled".to_string(),
                                "已取消执行".to_string(),
                                Some("工作流已取消".to_string()),
                            )
                        } else {
                            let err_msg = if join_err.is_panic() {
                                format!("节点 '{}' 执行发生 panic: {}", node.label, join_err)
                            } else {
                                format!("节点 '{}' 执行任务异常中止: {}", node.label, join_err)
                            };
                            (
                                "failed".to_string(),
                                format!("执行异常: {}", err_msg),
                                Some(err_msg),
                            )
                        };
                    let res = NodeExecResult {
                        run: WorkflowNodeRun {
                            node_id: node.id,
                            label: node.label,
                            kind: node.kind,
                            status,
                            duration_ms: started.elapsed().as_millis(),
                            summary,
                            error,
                            branch_taken: None,
                            strm_created: 0,
                            strm_deleted: 0,
                            changed_count: 0,
                        },
                        dedupe_found: 0,
                    };
                    self.state
                        .apply_node_result(res, node.on_error, &self.graph.outgoing);
                }
            }
        }
    }

    pub(super) async fn handle_join_and_checkpoint(&mut self, join_res: NodeJoinResult) {
        self.handle_join_result(join_res);
        self.checkpoint(false).await;
    }

    pub(super) fn spawn_ready_nodes(&mut self) {
        let mut spawned_any = false;
        while !self.ready_queue.is_empty() {
            if self.ctrl.is_cancelled() || self.ctrl.is_paused() {
                break;
            }
            let Ok(permit) = Arc::clone(&self.node_sem).try_acquire_owned() else {
                break;
            };
            let Some((node, ctx)) = self.ready_queue.pop_front() else {
                break;
            };
            let node_meta = node.clone();
            let node_started = Instant::now();
            let nid = node.id.clone();
            let nlabel = node.label.clone();
            let policy = node.on_error;
            let (c, wn, ts, node_ctrl) = (
                self.coord.clone(),
                self.wf.name.clone(),
                self.trigger_source.to_string(),
                Arc::clone(self.ctrl),
            );
            self.active_labels.insert(nid.clone(), nlabel);
            let handle = self.join_set.spawn(async move {
                let res = execute_single_node(c, wn, ts, node, ctx, node_ctrl).await;
                drop(permit);
                (nid, res, policy)
            });
            self.inflight_tasks
                .insert(handle.id(), (node_meta, node_started));
            spawned_any = true;
        }
        if spawned_any {
            self.update_active_progress();
        }
    }
}
