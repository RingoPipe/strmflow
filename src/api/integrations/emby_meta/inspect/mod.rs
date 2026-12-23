mod classify;
mod plan;
mod scope;

pub(in crate::api::integrations) use plan::inspect_manual_emby_metadata;
pub(super) use plan::inspect_manual_emby_metadata_plan;
