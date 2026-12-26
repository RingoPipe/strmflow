mod audit;
mod client;
mod cover;
mod enrich;
mod library;
mod refresh;
mod specs;
mod subtitles;

#[cfg(test)]
mod tests;

pub use crate::models::EmbyLibraryBrief;
pub use audit::{
    audit_emby_library, resolve_confined_audit_roots, scan_local_strms_sync, AuditGhostItem,
    AuditInvalidStrm, AuditProbeCategory, AuditProbeSample, AuditProbeSummary, AuditUnindexedStrm,
    EmbyAuditReport, EmbyAuditRequest, LocalStrmScanResult,
};
pub use client::EmbyTestResult;
pub(super) use client::{test_emby_server, EmbyClient, MAX_CONCURRENT_EMBY_SERVERS};
pub(crate) use cover::fetch_tmdb_cover_bytes;
pub(crate) use cover::select_emby_public_link_for_webhook;
pub use cover::EmbyCoverFetchOptions;
pub(super) use enrich::{
    enrich_emby_media_card, enrich_emby_media_card_with_options, fetch_emby_batch_item_specs,
};
#[cfg(test)]
pub(super) use library::resolve_emby_library_name;
pub(super) use library::{CachedEmbyLibraryFolders, EmbyLibraryFoldersKey};
pub(super) use refresh::{
    manual_force_refresh_emby, manual_force_refresh_emby_report,
    manual_force_refresh_emby_with_options, notify_emby_changes, notify_emby_changes_preoptimized,
};
pub use refresh::{
    EmbyForceRefreshEntry, EmbyForceRefreshReport, EmbyManualRefreshMode, EmbyManualRefreshOptions,
};
#[cfg(test)]
pub(crate) use specs::parse_emby_media_card_from_payload;
pub(crate) use specs::{
    apply_specs_to_card, parse_emby_media_card_from_payload_with_mp, specs_from_card,
    SpecsConsensus,
};
#[cfg(test)]
pub(super) use subtitles::spawn_deferred_subtitle_recheck;
#[allow(unused_imports)]
pub(crate) use subtitles::{find_paired_strm_paths_for_subtitle, is_external_subtitle_path};
