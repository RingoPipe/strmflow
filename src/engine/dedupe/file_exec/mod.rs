mod dry_run;
mod ops;
mod permit;
mod pipeline;

pub(in crate::engine) use permit::acquire_permit_cancellable;
pub(super) use pipeline::execute_dedupe_on_nodes;
