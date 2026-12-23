use super::super::nodes::NodeExecResult;
use crate::models::{WorkflowEdge, WorkflowErrorPolicy};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EdgeState {
    Pending,
    Active,
    Inactive,
}

impl EdgeState {
    pub(crate) fn for_outgoing(
        res: &NodeExecResult,
        on_error: WorkflowErrorPolicy,
        edge: &WorkflowEdge,
    ) -> Self {
        if res.run.status == "cancelled"
            || (res.run.status == "failed" && on_error == WorkflowErrorPolicy::Stop)
        {
            return Self::Inactive;
        }
        if res.run.kind != "condition" {
            return Self::Active;
        }
        let branch = res.run.branch_taken.as_deref().unwrap_or("false");
        if edge.source_port == branch || edge.source_port == "out" {
            Self::Active
        } else {
            Self::Inactive
        }
    }
}
