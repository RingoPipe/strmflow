use super::super::super::{internal_err, ApiResult, ApiState};
use super::metrics::{
    collect_dashboard_media_with_emby, collect_dashboard_media_without_emby, collect_overview,
    poster_cache_control,
};
use super::types::{
    clamp_activity_limit, DashboardMediaQuery, EmbyPosterQuery, OverviewQuery, OverviewResp,
};
use crate::integrations::IntegrationDispatcher;
use crate::models::DashboardMediaResp;
use axum::{
    extract::{Path as AxumPath, Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};

pub(in crate::api::system) async fn get_overview(
    State(st): State<ApiState>,
    Query(q): Query<OverviewQuery>,
) -> ApiResult<OverviewResp> {
    let resp = collect_overview(&st, q.summary)
        .await
        .map_err(internal_err)?;
    Ok(Json(resp))
}

pub(in crate::api::system) async fn get_dashboard_media(
    State(st): State<ApiState>,
    Query(query): Query<DashboardMediaQuery>,
) -> ApiResult<DashboardMediaResp> {
    let activity_limit = clamp_activity_limit(query.limit);
    let resp = if !query.include_emby {
        collect_dashboard_media_without_emby(&st, activity_limit).await
    } else {
        collect_dashboard_media_with_emby(&st, activity_limit, query.force).await
    }
    .map_err(internal_err)?;
    Ok(Json(resp))
}

const MAX_POSTER_ID_LEN: usize = 128;

fn is_valid_poster_path_id(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= MAX_POSTER_ID_LEN
        && !raw.chars().any(char::is_control)
        && !raw.contains('/')
        && !raw.contains('\\')
        && !raw.contains("..")
}

pub(in crate::api::system) async fn proxy_emby_poster(
    State(st): State<ApiState>,
    AxumPath((server_id, item_id)): AxumPath<(String, String)>,
    Query(query): Query<EmbyPosterQuery>,
) -> Response {
    if !is_valid_poster_path_id(&server_id) || !is_valid_poster_path_id(&item_id) {
        return StatusCode::BAD_REQUEST.into_response();
    }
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
        .filter(|t| IntegrationDispatcher::is_valid_poster_tag(t));
    let cache_control = poster_cache_control(valid_tag);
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
