use crate::models::{
    DownstreamChangeEvent, EmbyLibrarySummary, EmbyPosterItem, EmbyServerConfig, MoviePilotConfig,
};
use anyhow::Result;
use reqwest::Client;
use std::collections::HashMap;

use super::IntegrationDispatcher;
use crate::integrations::{
    emby, emby_dashboard, moviepilot, EmbyForceRefreshReport, EmbyManualRefreshOptions,
    EmbyMediaNotifyCard, EmbyTestResult, MoviePilotTestResult,
};

impl IntegrationDispatcher {
    pub async fn test_emby_server(&self, srv: &EmbyServerConfig) -> Result<EmbyTestResult> {
        emby::test_emby_server(self, srv).await
    }

    pub async fn notify_emby_changes(
        &self,
        servers: &[EmbyServerConfig],
        events: &[DownstreamChangeEvent],
        protected_roots: &[String],
    ) -> Vec<String> {
        emby::notify_emby_changes(self, servers, events, protected_roots).await
    }

    pub(crate) async fn notify_emby_changes_preoptimized(
        &self,
        servers: &[EmbyServerConfig],
        optimized: &[DownstreamChangeEvent],
        raw_events: &[DownstreamChangeEvent],
        protected_roots: &[String],
    ) -> Vec<String> {
        emby::notify_emby_changes_preoptimized(
            self,
            servers,
            optimized,
            raw_events,
            protected_roots,
        )
        .await
    }

    pub async fn manual_force_refresh_emby(
        &self,
        servers: &[EmbyServerConfig],
        server_id: Option<&str>,
        target_path: &str,
        replace_all_metadata: bool,
        replace_all_images: bool,
    ) -> Result<Vec<String>> {
        emby::manual_force_refresh_emby(
            self,
            servers,
            server_id,
            target_path,
            replace_all_metadata,
            replace_all_images,
        )
        .await
    }

    pub async fn manual_force_refresh_emby_report(
        &self,
        servers: &[EmbyServerConfig],
        server_id: Option<&str>,
        target_path: &str,
        opts: EmbyManualRefreshOptions,
    ) -> Result<EmbyForceRefreshReport> {
        emby::manual_force_refresh_emby_report(self, servers, server_id, target_path, opts).await
    }

    pub async fn manual_force_refresh_emby_with_options(
        &self,
        servers: &[EmbyServerConfig],
        server_id: Option<&str>,
        target_path: &str,
        opts: EmbyManualRefreshOptions,
    ) -> Result<Vec<String>> {
        emby::manual_force_refresh_emby_with_options(self, servers, server_id, target_path, opts)
            .await
    }

    pub async fn fetch_emby_dashboard_snapshot(
        &self,
        servers: &[EmbyServerConfig],
        limit_per_server: usize,
    ) -> (
        Vec<EmbyLibrarySummary>,
        Vec<EmbyPosterItem>,
        HashMap<String, (String, Option<String>)>,
    ) {
        emby_dashboard::fetch_emby_dashboard_snapshot(self, servers, limit_per_server).await
    }

    pub fn peek_cached_emby_title_posters(
        &self,
        servers: &[EmbyServerConfig],
        limit_per_server: usize,
    ) -> Option<HashMap<String, (String, Option<String>)>> {
        emby_dashboard::peek_cached_emby_title_posters(self, servers, limit_per_server)
    }

    pub async fn fetch_emby_dashboard_snapshot_cached(
        &self,
        servers: &[EmbyServerConfig],
        limit_per_server: usize,
        force_refresh: bool,
    ) -> (
        Vec<EmbyLibrarySummary>,
        Vec<EmbyPosterItem>,
        HashMap<String, (String, Option<String>)>,
    ) {
        emby_dashboard::fetch_emby_dashboard_snapshot_cached(
            self,
            servers,
            limit_per_server,
            force_refresh,
        )
        .await
    }

    #[allow(dead_code)]
    pub fn validate_poster_content_type(raw: Option<&str>) -> Result<&'static str> {
        emby_dashboard::validate_poster_content_type(raw)
    }

    pub async fn proxy_emby_poster(
        &self,
        srv: &EmbyServerConfig,
        item_id: &str,
    ) -> Result<(Vec<u8>, &'static str)> {
        emby_dashboard::proxy_emby_poster(self, srv, item_id).await
    }

    pub async fn proxy_emby_poster_cached(
        &self,
        srv: &EmbyServerConfig,
        item_id: &str,
        tag: Option<&str>,
        prefer_webp: bool,
    ) -> Result<(Vec<u8>, &'static str)> {
        emby_dashboard::proxy_emby_poster_cached(self, srv, item_id, tag, prefer_webp).await
    }

    pub fn is_valid_poster_tag(tag: &str) -> bool {
        emby_dashboard::is_valid_poster_tag(tag)
    }

    pub fn normalize_media_title_key(raw: &str) -> String {
        emby_dashboard::normalize_media_title_key(raw)
    }

    pub async fn enrich_emby_media_card(
        &self,
        servers: &[EmbyServerConfig],
        payload: &serde_json::Value,
        uploaded_image: Option<(Vec<u8>, &'static str)>,
    ) -> EmbyMediaNotifyCard {
        emby::enrich_emby_media_card(self, servers, payload, uploaded_image).await
    }

    pub async fn enrich_emby_media_card_with_options(
        &self,
        servers: &[EmbyServerConfig],
        payload: &serde_json::Value,
        uploaded_image: Option<(Vec<u8>, &'static str)>,
        http_client: Option<&Client>,
        cover_opts: Option<&emby::EmbyCoverFetchOptions<'_>>,
        server_id_hint: Option<&str>,
    ) -> EmbyMediaNotifyCard {
        emby::enrich_emby_media_card_with_options(
            self,
            servers,
            payload,
            uploaded_image,
            http_client,
            cover_opts,
            server_id_hint,
        )
        .await
    }

    pub async fn test_moviepilot_connection(
        &self,
        cfg: &MoviePilotConfig,
    ) -> Result<MoviePilotTestResult> {
        moviepilot::fetch_rename_formats(self, cfg).await
    }
}
