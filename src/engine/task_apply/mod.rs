#![warn(clippy::too_many_lines)]

mod breaker;
mod classify;
mod commit;
mod coordinator;
mod deletes;
mod state;
mod strm_stage;
#[cfg(test)]
mod test_harness;
mod transfers;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

#[cfg(test)]
pub(super) use state::TaskApplyTestReq;
pub(super) use state::{DeferredApprovalTelemetry, TaskDeferredTransferCtx, TaskLocalApplyOutput};
