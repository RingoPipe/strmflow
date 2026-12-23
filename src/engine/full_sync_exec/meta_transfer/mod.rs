mod mapping;
mod phase;
mod upload;

pub(super) use phase::{run_deferred_mapping_meta_phase, DeferredMetaPhaseTarget};
pub(super) use upload::execute_deferred_full_sync_local_meta_uploads;
