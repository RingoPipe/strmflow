use super::super::template::UpstreamContext;
use crate::models::WorkflowNodeRun;

#[derive(Debug, Clone, Default)]
pub(crate) struct NodeExecOutput {
    pub summary: String,
    pub branch_taken: Option<String>,
    pub strm_created: usize,
    pub strm_deleted: usize,
    pub changed_count: usize,
    pub dedupe_found: usize,
}

impl NodeExecOutput {
    pub(crate) fn with_summary(summary: impl Into<String>) -> Self {
        Self {
            summary: summary.into(),
            ..Default::default()
        }
    }

    pub(crate) fn passthrough(
        summary: impl Into<String>,
        branch_taken: Option<String>,
        ctx: &UpstreamContext,
    ) -> Self {
        Self {
            summary: summary.into(),
            branch_taken,
            strm_created: ctx.strm_created,
            strm_deleted: ctx.strm_deleted,
            changed_count: ctx.changed_count,
            dedupe_found: ctx.dedupe_found,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct NodeExecResult {
    pub run: WorkflowNodeRun,
    pub dedupe_found: usize,
}
