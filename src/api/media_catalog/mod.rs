#![warn(clippy::too_many_lines)]

use crate::api::{bad_request_err, err_resp, internal_err, ApiResult, ApiState};
use crate::cron_expr::validate_cron_expr;
use crate::media_catalog::{
    execute_catalog_migration, get_media_catalog_entry_detail, list_task_media_catalog,
    merge_version_filenames, normalize_poster_target_width, resolve_catalog_poster_bytes,
    run_media_migration_rule, save_media_series_override, CatalogPosterLookup,
    MediaCatalogEntryDetail, MediaCatalogListResp, MediaCatalogMigrateReq, MediaCatalogMigrateResp,
    MediaSeriesOverrideReq, MergeVersionsReq, MergeVersionsResp, RuleEvalReport,
};
use crate::models::MediaMigrationRule;
use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use serde::Deserialize;
use uuid::Uuid;

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route("/media-catalog/entries", get(list_entries))
        .route(
            "/media-catalog/entry/:task_id/:folder_id",
            get(get_entry_detail),
        )
        .route("/media-catalog/override", put(upsert_series_override))
        .route("/media-catalog/migrate", post(migrate_entries))
        .route("/media-catalog/merge-versions", post(merge_versions))
        .route("/media-catalog/poster", get(get_poster))
        .route("/media-catalog/rules", get(list_rules).post(create_rule))
        .route(
            "/media-catalog/rules/:id",
            put(update_rule).delete(delete_rule),
        )
        .route("/media-catalog/rules/:id/run", post(run_rule))
}

#[derive(Deserialize, Default)]
struct ListEntriesQuery {
    task_id: String,
    #[serde(default)]
    refresh: bool,
}

#[derive(Deserialize, Default)]
struct EntryDetailQuery {
    #[serde(default)]
    refresh: bool,
}

#[derive(Deserialize, Default)]
struct PosterQuery {
    #[serde(default)]
    task_id: String,
    #[serde(default)]
    rel_path: String,
    #[serde(default)]
    tmdb_id: Option<i64>,
    #[serde(default)]
    bangumi_id: Option<i64>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    year: Option<u32>,
    #[serde(default)]
    media_kind: String,
    #[serde(default)]
    w: Option<u32>,
}

#[derive(Deserialize, Default)]
struct RunRuleReq {
    #[serde(default)]
    dry_run: bool,
}

async fn list_entries(
    State(st): State<ApiState>,
    Query(q): Query<ListEntriesQuery>,
) -> ApiResult<MediaCatalogListResp> {
    if q.task_id.trim().is_empty() {
        return Err(bad_request_err("task_id 不能为空"));
    }
    let resp = list_task_media_catalog(&st.coord, q.task_id.trim(), q.refresh)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(resp))
}

async fn get_entry_detail(
    State(st): State<ApiState>,
    Path((task_id, folder_id)): Path<(String, String)>,
    Query(q): Query<EntryDetailQuery>,
) -> ApiResult<MediaCatalogEntryDetail> {
    let detail = get_media_catalog_entry_detail(&st.coord, &task_id, &folder_id, q.refresh)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(detail))
}

async fn upsert_series_override(
    State(st): State<ApiState>,
    Json(req): Json<MediaSeriesOverrideReq>,
) -> ApiResult<MediaCatalogEntryDetail> {
    if req.task_id.trim().is_empty() || req.folder_id.trim().is_empty() {
        return Err(bad_request_err("task_id 与 folder_id 不能为空"));
    }
    let detail = save_media_series_override(&st.coord, &req)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(detail))
}

async fn migrate_entries(
    State(st): State<ApiState>,
    Json(req): Json<MediaCatalogMigrateReq>,
) -> ApiResult<MediaCatalogMigrateResp> {
    if req.src_task_id.trim().is_empty() || req.dst_task_id.trim().is_empty() {
        return Err(bad_request_err("必须指定源同步任务和目标同步任务"));
    }
    if req.items.is_empty() {
        return Err(bad_request_err("请至少选择一个待迁移条目"));
    }
    let resp = execute_catalog_migration(&st.coord, &req)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(resp))
}

async fn merge_versions(
    State(st): State<ApiState>,
    Json(req): Json<MergeVersionsReq>,
) -> ApiResult<MergeVersionsResp> {
    if req.task_id.trim().is_empty() || req.target_release_group.trim().is_empty() {
        return Err(bad_request_err("必须指定同步任务与目标制作组名称"));
    }
    if req.file_ids.is_empty() {
        return Err(bad_request_err("请至少包含一个待重命名文件"));
    }
    let resp = merge_version_filenames(&st.coord, &req)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(resp))
}

async fn get_poster(State(st): State<ApiState>, Query(q): Query<PosterQuery>) -> Response {
    let Ok(cfg) = st.coord.db.load_config() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let Some((bytes, mime)) = resolve_catalog_poster_bytes(
        &st.coord,
        &cfg,
        &CatalogPosterLookup {
            task_id: q.task_id.trim(),
            rel_path: q.rel_path.trim(),
            tmdb_id: q.tmdb_id,
            bangumi_id: q.bangumi_id,
            title: q.title.trim(),
            year: q.year,
            media_kind: q.media_kind.trim(),
            target_width: normalize_poster_target_width(q.w),
        },
    )
    .await
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "public, max-age=1800")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn list_rules(State(st): State<ApiState>) -> ApiResult<Vec<MediaMigrationRule>> {
    let rules = st
        .coord
        .db
        .list_media_migration_rules()
        .await
        .map_err(internal_err)?;
    Ok(Json(rules))
}

fn validate_rule(rule: &MediaMigrationRule) -> Result<(), String> {
    if rule.name.trim().is_empty() {
        return Err("规则名称不能为空".to_string());
    }
    if rule.src_task_id.trim().is_empty() || rule.dst_task_id.trim().is_empty() {
        return Err("必须选择源同步任务和目标同步任务".to_string());
    }
    if rule.src_task_id.trim() == rule.dst_task_id.trim() && rule.dst_subpath.trim().is_empty() {
        return Err("源任务与目标任务相同时，必须指定目标子路径".to_string());
    }
    if !rule.cron_expr.trim().is_empty() {
        validate_cron_expr(rule.cron_expr.trim()).map_err(|e| format!("Cron 表达式无效: {}", e))?;
    }
    Ok(())
}

fn normalize_rule_fields(rule: &mut MediaMigrationRule) {
    rule.name = rule.name.trim().to_string();
    rule.src_task_id = rule.src_task_id.trim().to_string();
    rule.dst_task_id = rule.dst_task_id.trim().to_string();
    rule.cron_expr = rule.cron_expr.trim().to_string();
    rule.dst_subpath = rule.dst_subpath.trim().to_string();
}

async fn create_rule(
    State(st): State<ApiState>,
    Json(mut rule): Json<MediaMigrationRule>,
) -> ApiResult<MediaMigrationRule> {
    validate_rule(&rule).map_err(bad_request_err)?;
    rule.id = if rule.id.trim().is_empty() {
        Uuid::new_v4().to_string()
    } else {
        rule.id.trim().to_string()
    };
    normalize_rule_fields(&mut rule);
    st.coord
        .db
        .upsert_media_migration_rule(&rule)
        .await
        .map_err(internal_err)?;
    Ok(Json(rule))
}

async fn update_rule(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(mut rule): Json<MediaMigrationRule>,
) -> ApiResult<MediaMigrationRule> {
    validate_rule(&rule).map_err(bad_request_err)?;
    rule.id = id;
    normalize_rule_fields(&mut rule);
    st.coord
        .db
        .upsert_media_migration_rule(&rule)
        .await
        .map_err(internal_err)?;
    Ok(Json(rule))
}

async fn delete_rule(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<serde_json::Value> {
    let deleted = st
        .coord
        .db
        .delete_media_migration_rule(&id)
        .await
        .map_err(internal_err)?;
    if !deleted {
        return Err(err_resp(StatusCode::NOT_FOUND, "自动归档规则不存在"));
    }
    Ok(Json(serde_json::json!({ "deleted": true, "id": id })))
}

async fn run_rule(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(req): Json<RunRuleReq>,
) -> ApiResult<RuleEvalReport> {
    let report = run_media_migration_rule(&st.coord, &id, req.dry_run)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(report))
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "../tests/media_catalog.rs"]
mod tests;
