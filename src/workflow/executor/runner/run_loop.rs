use super::super::state::ExecState;
use crate::engine::{JobControl, SyncCoordinator};
use crate::models::{WorkflowDefinition, WorkflowErrorPolicy, WorkflowNode};
use crate::workflow::dag::WorkflowGraph;
use crate::workflow::nodes::NodeExecResult;
use crate::workflow::template::UpstreamContext;
use chrono::Utc;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

pub(super) type NodeJoinOutput = (String, NodeExecResult, WorkflowErrorPolicy);
pub(super) type NodeJoinResult =
    std::result::Result<(tokio::task::Id, NodeJoinOutput), tokio::task::JoinError>;

pub(super) struct RunLoop<'a> {
    pub(super) coord: &'a SyncCoordinator,
    pub(super) wf: &'a WorkflowDefinition,
    pub(super) run_id: &'a str,
    pub(super) trigger_source: &'a str,
    pub(super) started_at: chrono::DateTime<Utc>,
    pub(super) t0: Instant,
    pub(super) job_id: &'a str,
    pub(super) ctrl: &'a Arc<JobControl>,
    pub(super) graph: WorkflowGraph,
    pub(super) total_reachable: usize,
    pub(super) state: ExecState,
    pub(super) node_sem: Arc<Semaphore>,
    pub(super) ready_queue: VecDeque<(WorkflowNode, UpstreamContext)>,
    pub(super) join_set: JoinSet<NodeJoinOutput>,
    pub(super) inflight_tasks: HashMap<tokio::task::Id, (WorkflowNode, Instant)>,
    pub(super) active_labels: HashMap<String, String>,
}

impl<'a> RunLoop<'a> {
    pub(super) async fn run(&mut self, trigger_payload: &Value) -> bool {
        self.checkpoint(true).await;

        loop {
            if self.ctrl.is_cancelled() {
                break;
            }

            for item in self
                .state
                .collect_ready_and_skipped(self.wf, &self.graph, trigger_payload)
            {
                self.ready_queue.push_back(item);
            }

            if self.join_set.is_empty() && self.ready_queue.is_empty() {
                break;
            }

            if self.ctrl.is_paused() {
                if self.wait_while_paused().await {
                    break;
                }
                continue;
            }

            self.spawn_ready_nodes();

            if self.ctrl.is_cancelled() {
                break;
            }
            if self.ctrl.is_paused() {
                continue;
            }

            if self.join_set.is_empty() {
                if self.ready_queue.is_empty() {
                    break;
                }
                continue;
            }

            if self.wait_next_event().await {
                break;
            }
        }

        let was_cancelled = self.ctrl.is_cancelled();
        if was_cancelled {
            self.drain_cancelled_tasks().await;
            self.state.mark_remaining_cancelled_skipped(self.wf);
        }
        was_cancelled
    }
}
