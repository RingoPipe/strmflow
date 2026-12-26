mod abort;
mod admin;
mod auth;
mod calibration;
mod drive;
mod http;
mod hub;
mod pool;
#[cfg(test)]
mod testing;
mod transport;
mod tree;

pub(in crate::gdrive) use abort::{
    AbortReason, ControlledJsonOutcome, ControlledTokenOutcome, RequestAbortCtx,
};
#[allow(unused_imports)]
pub use admin::{
    check_drive_member_headroom, extract_gcp_project_from_sa_email, free_google_group_manage_url,
    is_free_google_group_email, is_user_managed_sa_email, match_permissions_for_revoke,
    plan_next_sa_ids, sanitize_gcp_project_display_name, sanitize_sa_prefix, GdriveAdminClient,
};
#[allow(unused_imports)]
pub use auth::{
    build_oauth_authorize_url, build_oauth_authorize_url_with_options, oauth_scope_for_mode,
    parse_service_account_jsons, resolve_oauth_scopes, sign_service_account_jwt, GdriveAuthClient,
    ParsedServiceAccountJson,
};
#[allow(unused_imports)]
pub(in crate::gdrive) use auth::{
    AuthBackoffState, CachedSigningKey, CachedToken, DEFAULT_TOKEN_TTL_SECS, MAX_TOKEN_TTL_SECS,
    TOKEN_EXPIRY_SAFETY_MARGIN_SECS,
};
#[allow(unused_imports)]
pub use calibration::{
    auto_cloud_write_streams, auto_meta_download_streams, count_distinct_projects,
    hard_cloud_write_stream_cap, hard_meta_download_stream_cap, hard_tree_stream_cap,
    recommended_cloud_write_stream_cap, recommended_meta_download_stream_cap,
    recommended_tree_stream_cap, RampDecision, RampUpCalibrator,
};
#[allow(unused_imports)]
pub use drive::{
    classify_drive_capabilities, watch_register_http_error, DriveChangeEntry, GdriveDriveClient,
    MetadataUploadSpec, ResumableUploadSpec, SharedDriveBrief, WatchRegistration,
};
#[allow(unused_imports)]
pub use http::format_google_api_hard_error;
pub(in crate::gdrive) use hub::{
    clock_now, AccountRuntimeState, HubInner, PoolState, MIN_CALIBRATION_INTERVAL,
};
#[allow(unused_imports)]
pub use hub::{
    GoogleDriveHub, PoolErrorHook, DEFAULT_API_BASE_URL, DEFAULT_CALIBRATION_INTERVAL,
    DEFAULT_OAUTH_BASE_URL,
};
#[allow(unused_imports)]
pub use pool::{
    classify_drive_scoped_error, classify_error, classify_error_for_op, AccountCallGuard,
    CopyFileRequest, GdrivePoolClient, PoolCallCtx, PoolErrorKind, UploadFileRequest,
    DEFAULT_DRIVE_DENIAL_TTL,
};
#[cfg(test)]
pub(crate) use testing::test_sa_private_key_pem;
pub use transport::PreparedGDriveReconfigure;
#[allow(unused_imports)]
pub use tree::{
    build_time_shards, recommended_workers_for_nodes, split_time_shard_remaining, GdriveTreeClient,
    PooledPullPlan, PooledPullResult, ShardedPullCallbacks, ShardedPullConfig, TimeShard,
};

pub(in crate::gdrive) use crate::models::AccountHealthSnapshot;

#[cfg(test)]
mod tests;
