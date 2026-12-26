mod alist;
mod dispatcher;
mod emby;
mod emby_dashboard;
mod events;
mod http;
mod mapping;
pub mod media_meta;
mod moviepilot;
mod notifications;
mod notify_queue;
mod rclone;
mod report;
mod telegram_client;
mod telegram_fmt;
mod telegram_rich_validator;
mod webhooks;
mod wechat;

#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub use crate::path_utils::{is_strict_descendant_path, norm_slash_path, parent_slash_path};
pub use dispatcher::IntegrationDispatcher;
pub use emby::{
    audit_emby_library, resolve_confined_audit_roots, scan_local_strms_sync, AuditGhostItem,
    AuditInvalidStrm, AuditProbeCategory, AuditProbeSample, AuditProbeSummary, AuditUnindexedStrm,
    EmbyAuditReport, EmbyAuditRequest, EmbyCoverFetchOptions, EmbyForceRefreshEntry,
    EmbyForceRefreshReport, EmbyLibraryBrief, EmbyManualRefreshMode, EmbyManualRefreshOptions,
    EmbyTestResult, LocalStrmScanResult,
};
pub(crate) use emby::{
    fetch_tmdb_cover_bytes, parse_emby_media_card_from_payload_with_mp,
    select_emby_public_link_for_webhook,
};
#[allow(unused_imports)]
pub use events::{optimize_deep_refresh_paths, optimize_downstream_events};
pub(crate) use mapping::{
    extract_emby_webhook_server_hints, resolve_emby_aggregate_server_key,
    resolve_emby_enrichment_server, resolve_emby_webhook_server, reverse_map_emby_path,
    EmbyServerResolution,
};
pub use moviepilot::MoviePilotTestResult;
pub use notifications::EmbyMediaNotifyCard;
pub(crate) use notify_queue::{resolve_emby_local_roots, DeferredEmbyBatchInput};
pub use rclone::RcloneRefreshHint;
pub use report::DispatchReport;
pub use telegram_fmt::{
    transpile_standard_to_rich_html, validate_telegram_template_draft,
    TelegramTemplateValidationResult,
};

#[cfg(test)]
#[allow(unused_imports)]
use crate::models::*;
#[cfg(test)]
#[allow(unused_imports)]
use emby_dashboard::MAX_CONCURRENT_REMOTE_COVER_FETCHES;
#[cfg(test)]
#[allow(unused_imports)]
use reqwest::Client;
#[cfg(test)]
#[allow(unused_imports)]
use std::collections::HashMap;
#[cfg(test)]
#[allow(unused_imports)]
use std::sync::Arc;
#[cfg(test)]
#[allow(unused_imports)]
use std::time::Duration;
