use super::super::{internal_err, ApiResult, ApiState};
use super::format_uptime;
use crate::integrations::IntegrationDispatcher;
use crate::models::{ActiveJob, DashboardMediaResp, SyncExecutionStats};
use axum::{
    extract::{Path as AxumPath, Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
pub(super) struct OverviewResp {
    total_accounts: usize,
    total_drives: usize,
    total_indexed_nodes: i64,
    total_tasks: usize,
    enabled_tasks: usize,
    active_watches: usize,
    pending_approvals: usize,
    today_completed_tasks: usize,
    history_completed_tasks: usize,
    uptime_seconds: u64,
    uptime_display: String,
    recent_history: Vec<(String, SyncExecutionStats)>,
    active_jobs: Vec<ActiveJob>,
}

#[derive(Deserialize)]
pub(super) struct OverviewQuery {
    #[serde(default)]
    summary: bool,
}

pub(super) async fn get_overview(
    State(st): State<ApiState>,
    Query(q): Query<OverviewQuery>,
) -> ApiResult<OverviewResp> {
    let summary = q.summary;
    let (counts, history) = st
        .coord
        .db
        .run_blocking(move |db| {
            let counts = db.get_overview_counts()?;
            let history = if summary {
                Vec::new()
            } else {
                db.list_history(15)?
            };
            Ok((counts, history))
        })
        .await
        .map_err(internal_err)?;
    let up_secs = st.coord.started_at.elapsed().as_secs();
    let active_jobs = if summary {
        Vec::new()
    } else {
        st.coord.list_active_jobs()
    };

    Ok(Json(OverviewResp {
        total_accounts: counts.total_accounts,
        total_drives: counts.total_drives,
        total_indexed_nodes: counts.total_indexed_nodes,
        total_tasks: counts.total_tasks,
        enabled_tasks: counts.enabled_tasks,
        active_watches: counts.active_watches,
        pending_approvals: counts.pending_approvals,
        today_completed_tasks: counts.today_completed_tasks,
        history_completed_tasks: counts.history_completed_tasks,
        uptime_seconds: up_secs,
        uptime_display: format_uptime(up_secs),
        recent_history: history,
        active_jobs,
    }))
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
pub(super) struct DashboardMediaQuery {
    #[serde(default = "default_true")]
    include_emby: bool,
    #[serde(default)]
    force: bool,
    #[serde(default)]
    limit: Option<usize>,
}

pub(super) async fn get_dashboard_media(
    State(st): State<ApiState>,
    Query(query): Query<DashboardMediaQuery>,
) -> ApiResult<DashboardMediaResp> {
    let activity_limit = query.limit.unwrap_or(20).clamp(1, 200);
    if !query.include_emby {
        let (mut recent_added, mut recent_deleted) = st
            .coord
            .db
            .run_blocking(move |db| {
                let recent_added =
                    db.list_media_activities(&["added", "updated"], activity_limit)?;
                let recent_deleted = db.list_media_activities(
                    &["deleted", "folder_deleted", "spared"],
                    activity_limit,
                )?;
                Ok((recent_added, recent_deleted))
            })
            .await
            .map_err(internal_err)?;

        let mut emby_cache_hit = false;
        if let Ok(cfg) = st.coord.db.load_config() {
            for rec in recent_added.iter_mut().chain(recent_deleted.iter_mut()) {
                rec.release_summary = crate::models::build_activity_release_summary(
                    rec,
                    &cfg.moviepilot.movie_rename_format,
                    &cfg.moviepilot.tv_rename_format,
                );
            }
            if let Some(title_poster_map) = st
                .coord
                .dispatcher
                .peek_cached_emby_title_posters(&cfg.emby_servers, 16)
            {
                emby_cache_hit = cfg.emby_servers.iter().any(|s| s.enabled);
                for rec in recent_added.iter_mut().chain(recent_deleted.iter_mut()) {
                    let key = IntegrationDispatcher::normalize_media_title_key(&rec.media_title);
                    if let Some((poster, web_url)) = title_poster_map.get(&key) {
                        rec.poster_url = Some(poster.clone());
                        rec.emby_web_url = web_url.clone();
                    }
                }
            }
        }

        return Ok(Json(DashboardMediaResp {
            emby_connected: emby_cache_hit,
            emby_summaries: Vec::new(),
            latest_items: Vec::new(),
            recent_added,
            recent_deleted,
            today_added_count: 0,
            today_deleted_count: 0,
        }));
    }

    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let (emby_summaries, latest_items, title_poster_map) = st
        .coord
        .dispatcher
        .fetch_emby_dashboard_snapshot_cached(&cfg.emby_servers, 16, query.force)
        .await;

    let (mut recent_added, mut recent_deleted, (today_added_count, today_deleted_count)) = st
        .coord
        .db
        .run_blocking(move |db| {
            let recent_added = db.list_media_activities(&["added", "updated"], activity_limit)?;
            let recent_deleted =
                db.list_media_activities(&["deleted", "folder_deleted", "spared"], activity_limit)?;
            let counts = db.count_today_media_activities()?;
            Ok((recent_added, recent_deleted, counts))
        })
        .await
        .map_err(internal_err)?;

    for rec in recent_added.iter_mut().chain(recent_deleted.iter_mut()) {
        rec.release_summary = crate::models::build_activity_release_summary(
            rec,
            &cfg.moviepilot.movie_rename_format,
            &cfg.moviepilot.tv_rename_format,
        );
        let key = IntegrationDispatcher::normalize_media_title_key(&rec.media_title);
        if let Some((poster, web_url)) = title_poster_map.get(&key) {
            rec.poster_url = Some(poster.clone());
            rec.emby_web_url = web_url.clone();
        }
    }

    Ok(Json(DashboardMediaResp {
        emby_connected: !emby_summaries.is_empty(),
        emby_summaries,
        latest_items,
        recent_added,
        recent_deleted,
        today_added_count,
        today_deleted_count,
    }))
}

#[derive(Deserialize)]
pub(super) struct EmbyPosterQuery {
    #[serde(default)]
    tag: Option<String>,
}

pub(super) async fn proxy_emby_poster(
    State(st): State<ApiState>,
    AxumPath((server_id, item_id)): AxumPath<(String, String)>,
    Query(query): Query<EmbyPosterQuery>,
) -> Response {
    let cfg = match st.coord.db.load_config() {
        Ok(c) => c,
        Err(err) => {
            tracing::error!(
                server_id = %server_id,
                item_id = %item_id,
                error = %err,
                "proxy_emby_poster failed to load configuration"
            );
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    let Some(srv) = cfg.emby_servers.iter().find(|s| s.id == server_id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let valid_tag = query
        .tag
        .as_deref()
        .map(str::trim)
        .filter(|t| crate::integrations::IntegrationDispatcher::is_valid_poster_tag(t));
    let cache_control = if valid_tag.is_some() {
        "private, max-age=604800, immutable"
    } else {
        "private, max-age=3600, stale-while-revalidate=600"
    };
    match st
        .coord
        .dispatcher
        .proxy_emby_poster_cached(srv, &item_id, valid_tag, true)
        .await
    {
        Ok((bytes, ctype)) => (
            [
                (header::CONTENT_TYPE, ctype),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::CACHE_CONTROL, cache_control),
            ],
            bytes,
        )
            .into_response(),
        Err(err) => {
            tracing::warn!(
                server_id = %server_id,
                item_id = %item_id,
                error = %err,
                "proxy_emby_poster failed to fetch poster from Emby"
            );
            StatusCode::NOT_FOUND.into_response()
        }
    }
}
