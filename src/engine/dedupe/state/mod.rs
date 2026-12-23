mod model;
mod reporting;
mod snapshot;
mod transitions;

pub(super) use model::{
    is_dedupe_cancelled, path_in_scope, DedupeGraphState, DedupeRunCtx, DirMergeTarget,
    DirMergeWork, FileOpCounter, FilePlanAcc, FilePlanGroup, MovedChild, PlannedFileOp,
};
pub(in crate::engine) use model::{DedupeExecutionContext, DedupePoolConfig};
