mod builder;
mod lifecycle;
mod media;
mod notify;
mod policy;
mod storage;
mod workflow_http;

use crate::outbound::OutboundPolicy;
use parking_lot::{Mutex, RwLock};
use reqwest::Client;
use std::collections::HashMap;
use std::sync::Arc;
#[cfg(test)]
use std::time::Duration;

use super::emby::{CachedEmbyLibraryFolders, EmbyLibraryFoldersKey};
use super::emby_dashboard::{DashboardSnapshotCache, EmbyPosterCache};
use super::mapping::InFlightLocalProbes;
use super::moviepilot::{CachedMoviePilotRecognize, MoviePilotRecognizeKey};
use super::wechat::{CachedWeChatToken, WeChatTokenKey};
use super::{alist, emby_dashboard, http, notify_queue, rclone, webhooks};

#[derive(Clone)]
pub struct IntegrationDispatcher {
    pub lan_client: Client,
    pub(in crate::integrations) in_flight_local_probes: InFlightLocalProbes,
    pub(in crate::integrations) outbound_policy: Arc<RwLock<OutboundPolicy>>,
    pub(in crate::integrations) circuit_breakers: Arc<http::CircuitBreakerRegistry>,
    pub(in crate::integrations) wechat_token_cache:
        Arc<RwLock<HashMap<WeChatTokenKey, CachedWeChatToken>>>,
    pub(in crate::integrations) wechat_token_locks:
        Arc<Mutex<HashMap<WeChatTokenKey, Arc<tokio::sync::Mutex<()>>>>>,
    pub(in crate::integrations) emby_library_folders_cache:
        Arc<RwLock<HashMap<EmbyLibraryFoldersKey, CachedEmbyLibraryFolders>>>,
    pub(in crate::integrations) emby_library_folders_locks:
        Arc<Mutex<HashMap<EmbyLibraryFoldersKey, Arc<tokio::sync::Mutex<()>>>>>,
    pub(in crate::integrations) moviepilot_recognize_cache:
        Arc<RwLock<HashMap<MoviePilotRecognizeKey, CachedMoviePilotRecognize>>>,
    pub(in crate::integrations) moviepilot_recognize_locks:
        Arc<Mutex<HashMap<MoviePilotRecognizeKey, Arc<tokio::sync::Mutex<()>>>>>,
    pub(in crate::integrations) moviepilot_recognize_semaphore: Arc<tokio::sync::Semaphore>,
    pub(in crate::integrations) poster_cache: Arc<Mutex<EmbyPosterCache>>,
    pub(in crate::integrations) poster_fetch_locks:
        Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    pub(in crate::integrations) remote_cover_semaphore: Arc<tokio::sync::Semaphore>,
    pub(in crate::integrations) dashboard_snapshot_cache: Arc<Mutex<DashboardSnapshotCache>>,
    pub(crate) notify_runtime: Arc<notify_queue::NotifyRuntime>,
    pub(in crate::integrations) deferred_subtitle_tasks: Arc<Mutex<tokio::task::JoinSet<()>>>,
    #[cfg(test)]
    pub(in crate::integrations) telegram_api_base: Option<String>,
    #[cfg(test)]
    pub(in crate::integrations) tmdb_api_base: Option<String>,
    #[cfg(test)]
    pub(in crate::integrations) tmdb_image_base: Option<String>,
    #[cfg(test)]
    pub(in crate::integrations) workflow_http_timeout: Option<Duration>,
}

impl IntegrationDispatcher {
    #[allow(dead_code)]
    pub const MAX_RCLONE_REFRESH_DIRS: usize = rclone::MAX_RCLONE_REFRESH_DIRS;
    #[allow(dead_code)]
    pub const MAX_CONCURRENT_RCLONE_TARGETS: usize = rclone::MAX_CONCURRENT_RCLONE_TARGETS;
    #[allow(dead_code)]
    pub const MAX_ALIST_REFRESH_DIRS: usize = alist::MAX_ALIST_REFRESH_DIRS;
    #[allow(dead_code)]
    pub const MAX_CONCURRENT_ALIST_TARGETS: usize = alist::MAX_CONCURRENT_ALIST_TARGETS;
    #[allow(dead_code)]
    pub const CLOUDDRIVE2_WEBHOOK_CHUNK_SIZE: usize = webhooks::CLOUDDRIVE2_WEBHOOK_CHUNK_SIZE;
    #[allow(dead_code)]
    pub const MAX_EMBY_POSTER_BYTES: usize = emby_dashboard::MAX_EMBY_POSTER_BYTES;
}
