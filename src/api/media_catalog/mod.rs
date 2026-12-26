#![warn(clippy::too_many_lines)]

use crate::api::{bad_request_err, err_resp, ApiResult, ApiState};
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

const MAX_CATALOG_ID_BYTES: usize = 128;
const MAX_CATALOG_REL_PATH_BYTES: usize = 1024;
const MAX_CATALOG_TITLE_BYTES: usize = 512;
const MAX_CATALOG_NAME_CHARS: usize = 200;
const MAX_CATALOG_BATCH_ITEMS: usize = 500;
const MAX_CATALOG_TOTAL_FILE_IDS: usize = 2000;
const MAX_CATALOG_RELEASE_GROUP_BYTES: usize = 128;
const MAX_CATALOG_PREFERRED_GROUPS: usize = 64;
const MAX_CATALOG_SUMMARY_BYTES: usize = 4096;
const POSTER_CSP: &str = "default-src 'none'; sandbox";
const GENERIC_INTERNAL_ERR_MSG: &str = "内部服务错误，请查看服务端日志";

fn sanitized_internal_err(e: impl std::fmt::Display) -> (StatusCode, Json<serde_json::Value>) {
    tracing::error!(error = %e, "Media catalog API internal error");
    err_resp(StatusCode::INTERNAL_SERVER_ERROR, GENERIC_INTERNAL_ERR_MSG)
}

fn validate_catalog_id<'a>(
    raw: &'a str,
    field: &str,
) -> Result<&'a str, (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(bad_request_err(format!("{} 不能为空", field)));
    }
    if trimmed.len() > MAX_CATALOG_ID_BYTES
        || trimmed.chars().any(char::is_control)
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || matches!(trimmed, "." | "..")
    {
        return Err(bad_request_err(format!("{} 无效", field)));
    }
    Ok(trimmed)
}

fn has_windows_drive_prefix(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes.len() == 2 || bytes[2] == b'/' || bytes[2] == b'\\')
}

fn validate_optional_safe_rel_path(
    raw: &str,
    field: &str,
) -> Result<String, (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > MAX_CATALOG_REL_PATH_BYTES || trimmed.chars().any(char::is_control) {
        return Err(bad_request_err(format!("{} 长度超限或包含非法字符", field)));
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') || has_windows_drive_prefix(trimmed) {
        return Err(bad_request_err(format!(
            "{} 不能以绝对路径或盘符开头",
            field
        )));
    }
    if trimmed.split(['/', '\\']).any(|seg| seg == "..") {
        return Err(bad_request_err(format!("{} 不能包含上级目录跳转", field)));
    }
    Ok(trimmed.to_string())
}

fn validate_release_group(raw: &str) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_CATALOG_RELEASE_GROUP_BYTES
        || trimmed.chars().any(char::is_control)
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(bad_request_err("目标制作组名称无效"));
    }
    Ok(())
}

fn validate_release_group_filter(
    raw: &str,
    err_msg: &str,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if trimmed.len() > MAX_CATALOG_RELEASE_GROUP_BYTES || raw.chars().any(char::is_control) {
        return Err(bad_request_err(err_msg));
    }
    Ok(())
}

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
    let task_id = validate_catalog_id(&q.task_id, "task_id")?;
    let resp = list_task_media_catalog(&st.coord, task_id, q.refresh)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(resp))
}

async fn get_entry_detail(
    State(st): State<ApiState>,
    Path((task_id, folder_id)): Path<(String, String)>,
    Query(q): Query<EntryDetailQuery>,
) -> ApiResult<MediaCatalogEntryDetail> {
    let task_id = validate_catalog_id(&task_id, "task_id")?;
    let folder_id = validate_catalog_id(&folder_id, "folder_id")?;
    let detail = get_media_catalog_entry_detail(&st.coord, task_id, folder_id, q.refresh)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(detail))
}

async fn upsert_series_override(
    State(st): State<ApiState>,
    Json(req): Json<MediaSeriesOverrideReq>,
) -> ApiResult<MediaCatalogEntryDetail> {
    validate_catalog_id(&req.task_id, "task_id")?;
    validate_catalog_id(&req.folder_id, "folder_id")?;
    if req.grouping_mode.len() > 64
        || req.grouping_mode.chars().any(char::is_control)
        || req.episode_group_id.len() > MAX_CATALOG_ID_BYTES
        || req.episode_group_id.chars().any(char::is_control)
        || req.episode_group_name.len() > 256
        || req.episode_group_name.chars().any(char::is_control)
    {
        return Err(bad_request_err("覆盖配置参数长度超限或包含非法字符"));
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
    validate_catalog_id(&req.src_task_id, "src_task_id")?;
    validate_catalog_id(&req.dst_task_id, "dst_task_id")?;
    validate_optional_safe_rel_path(&req.dst_subpath, "目标子路径")?;
    if req.conflict_policy.len() > 64 || req.conflict_policy.chars().any(char::is_control) {
        return Err(bad_request_err("冲突策略参数无效"));
    }
    if req.items.is_empty() {
        return Err(bad_request_err("请至少选择一个待迁移条目"));
    }
    if req.items.len() > MAX_CATALOG_BATCH_ITEMS {
        return Err(bad_request_err(format!(
            "单次最多迁移 {} 个条目",
            MAX_CATALOG_BATCH_ITEMS
        )));
    }
    let mut total_file_ids = 0usize;
    for item in &req.items {
        validate_catalog_id(&item.folder_id, "folder_id")?;
        if !item.season_folder_id.trim().is_empty() {
            validate_catalog_id(&item.season_folder_id, "season_folder_id")?;
        }
        if item.season_folder_name.len() > 256
            || item.season_folder_name.chars().any(char::is_control)
            || item.version_key.len() > 256
            || item.version_key.chars().any(char::is_control)
        {
            return Err(bad_request_err("迁移条目参数长度超限或包含非法字符"));
        }
        if !item.merge_target_group.trim().is_empty() {
            validate_release_group(&item.merge_target_group)?;
        }
        if item.merge_source_groups.len() > MAX_CATALOG_PREFERRED_GROUPS {
            return Err(bad_request_err("源制作组数量超出限制"));
        }
        for grp in &item.merge_source_groups {
            validate_release_group_filter(grp, "源制作组名称无效")?;
        }
        total_file_ids = total_file_ids.saturating_add(item.file_ids.len());
        if item.file_ids.len() > MAX_CATALOG_BATCH_ITEMS
            || total_file_ids > MAX_CATALOG_TOTAL_FILE_IDS
        {
            return Err(bad_request_err(format!(
                "单次迁移包含的文件 ID 数量不能超过 {}",
                MAX_CATALOG_TOTAL_FILE_IDS
            )));
        }
        for fid in &item.file_ids {
            validate_catalog_id(fid, "file_id")?;
        }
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
    validate_catalog_id(&req.task_id, "task_id")?;
    if !req.folder_id.trim().is_empty() {
        validate_catalog_id(&req.folder_id, "folder_id")?;
    }
    validate_release_group(&req.target_release_group)?;
    if req.source_release_groups.len() > MAX_CATALOG_PREFERRED_GROUPS {
        return Err(bad_request_err("源制作组数量超出限制"));
    }
    for grp in &req.source_release_groups {
        validate_release_group_filter(grp, "源制作组名称无效")?;
    }
    if req.file_ids.is_empty() {
        return Err(bad_request_err("请至少包含一个待重命名文件"));
    }
    if req.file_ids.len() > MAX_CATALOG_BATCH_ITEMS {
        return Err(bad_request_err(format!(
            "单次最多合并 {} 个文件",
            MAX_CATALOG_BATCH_ITEMS
        )));
    }
    for fid in &req.file_ids {
        validate_catalog_id(fid, "file_id")?;
    }
    let resp = merge_version_filenames(&st.coord, &req)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(resp))
}

fn validate_poster_query(q: &PosterQuery) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    let task_id = q.task_id.trim();
    if !task_id.is_empty() {
        validate_catalog_id(task_id, "task_id")?;
    }
    validate_optional_safe_rel_path(&q.rel_path, "rel_path")?;
    if q.title.trim().len() > MAX_CATALOG_TITLE_BYTES || q.title.chars().any(char::is_control) {
        return Err(bad_request_err("标题参数无效"));
    }
    if q.media_kind.trim().len() > 32 || q.media_kind.chars().any(char::is_control) {
        return Err(bad_request_err("媒体类型参数无效"));
    }
    Ok(())
}

async fn get_poster(State(st): State<ApiState>, Query(q): Query<PosterQuery>) -> Response {
    if let Err(err) = validate_poster_query(&q) {
        return err.into_response();
    }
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
        .header(header::CACHE_CONTROL, "private, max-age=1800")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CONTENT_SECURITY_POLICY, POSTER_CSP)
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn list_rules(State(st): State<ApiState>) -> ApiResult<Vec<MediaMigrationRule>> {
    let rules = st
        .coord
        .db
        .list_media_migration_rules()
        .await
        .map_err(sanitized_internal_err)?;
    Ok(Json(rules))
}

fn validate_rule(rule: &MediaMigrationRule) -> Result<(), String> {
    let name = rule.name.trim();
    if name.is_empty() {
        return Err("规则名称不能为空".to_string());
    }
    if name.chars().count() > MAX_CATALOG_NAME_CHARS || name.chars().any(char::is_control) {
        return Err("规则名称长度超限或包含控制字符".to_string());
    }
    let src_task_id = rule.src_task_id.trim();
    let dst_task_id = rule.dst_task_id.trim();
    if src_task_id.is_empty() || dst_task_id.is_empty() {
        return Err("必须选择源同步任务和目标同步任务".to_string());
    }
    validate_catalog_id(src_task_id, "src_task_id").map_err(|_| "任务 ID 参数无效".to_string())?;
    validate_catalog_id(dst_task_id, "dst_task_id").map_err(|_| "任务 ID 参数无效".to_string())?;
    if rule.conflict_policy.len() > 64 || rule.conflict_policy.chars().any(char::is_control) {
        return Err("冲突策略参数无效".to_string());
    }
    if rule.preferred_groups.len() > MAX_CATALOG_PREFERRED_GROUPS {
        return Err("偏好制作组数量超出限制".to_string());
    }
    for grp in &rule.preferred_groups {
        validate_release_group_filter(grp, "偏好制作组名称无效")
            .map_err(|_| "偏好制作组名称无效".to_string())?;
    }
    if rule.last_summary.len() > MAX_CATALOG_SUMMARY_BYTES {
        return Err("规则摘要长度超限".to_string());
    }
    validate_optional_safe_rel_path(&rule.dst_subpath, "目标子路径").map_err(|(_, body)| {
        body.0["error"]
            .as_str()
            .unwrap_or("目标子路径无效")
            .to_string()
    })?;
    if src_task_id == dst_task_id && rule.dst_subpath.trim().is_empty() {
        return Err("源任务与目标任务相同时，必须指定目标子路径".to_string());
    }
    if !rule.cron_expr.trim().is_empty() {
        if rule.cron_expr.trim().len() > MAX_CATALOG_ID_BYTES {
            return Err("Cron 表达式长度超限".to_string());
        }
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
        validate_catalog_id(&rule.id, "id")?.to_string()
    };
    normalize_rule_fields(&mut rule);
    st.coord
        .db
        .upsert_media_migration_rule(&rule)
        .await
        .map_err(sanitized_internal_err)?;
    Ok(Json(rule))
}

async fn update_rule(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(mut rule): Json<MediaMigrationRule>,
) -> ApiResult<MediaMigrationRule> {
    let clean_id = validate_catalog_id(&id, "id")?.to_string();
    validate_rule(&rule).map_err(bad_request_err)?;
    rule.id = clean_id;
    normalize_rule_fields(&mut rule);
    st.coord
        .db
        .upsert_media_migration_rule(&rule)
        .await
        .map_err(sanitized_internal_err)?;
    Ok(Json(rule))
}

async fn delete_rule(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<serde_json::Value> {
    let clean_id = validate_catalog_id(&id, "id")?;
    let deleted = st
        .coord
        .db
        .delete_media_migration_rule(clean_id)
        .await
        .map_err(sanitized_internal_err)?;
    if !deleted {
        return Err(err_resp(StatusCode::NOT_FOUND, "自动归档规则不存在"));
    }
    Ok(Json(serde_json::json!({ "deleted": true, "id": clean_id })))
}

async fn run_rule(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(req): Json<RunRuleReq>,
) -> ApiResult<RuleEvalReport> {
    let clean_id = validate_catalog_id(&id, "id")?;
    let report = run_media_migration_rule(&st.coord, clean_id, req.dry_run)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(report))
}

#[cfg(test)]
mod hardening_tests {
    use super::*;

    #[test]
    fn catalog_validators_reject_traversal_control_chars_and_oversized_inputs() {
        assert_eq!(
            validate_catalog_id("  ", "task_id").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_catalog_id("../etc", "task_id").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_catalog_id("..", "task_id").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_catalog_id(".", "folder_id").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_optional_safe_rel_path("C:\\Windows\\System32", "rel_path")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_optional_safe_rel_path("C:/foo", "rel_path")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_optional_safe_rel_path("C:", "rel_path")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_optional_safe_rel_path("B: The Beginning (2018)", "rel_path").unwrap(),
            "B: The Beginning (2018)"
        );
        assert_eq!(
            validate_catalog_id(&"a".repeat(MAX_CATALOG_ID_BYTES + 1), "task_id")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );

        assert_eq!(
            validate_optional_safe_rel_path("../secret", "rel_path")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_optional_safe_rel_path("Show/../../etc", "rel_path")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_optional_safe_rel_path("/abs/path", "rel_path")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_optional_safe_rel_path("  Archived/2026  ", "dst_subpath").unwrap(),
            "Archived/2026"
        );

        assert_eq!(
            validate_release_group("bad/group").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_release_group("GroupA/GroupB").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_release_group("..").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert!(validate_release_group("SubGroup-A").is_ok());

        assert!(validate_release_group_filter("GroupA/GroupB", "源制作组名称无效").is_ok());
        assert!(validate_release_group_filter("   ", "源制作组名称无效").is_ok());
        assert_eq!(
            validate_release_group_filter("GroupA\nGroupB", "源制作组名称无效")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_release_group_filter(
                &"g".repeat(MAX_CATALOG_RELEASE_GROUP_BYTES + 1),
                "源制作组名称无效"
            )
            .unwrap_err()
            .0,
            StatusCode::BAD_REQUEST
        );

        let mut rule = MediaMigrationRule {
            name: "Anime Archive".into(),
            src_task_id: "src-1".into(),
            dst_task_id: "dst-1".into(),
            preferred_groups: vec!["GroupA/GroupB".into()],
            ..Default::default()
        };
        assert!(validate_rule(&rule).is_ok());
        rule.preferred_groups = vec!["GroupA\0GroupB".into()];
        assert!(validate_rule(&rule).is_err());

        let (code, body) = sanitized_internal_err("sqlite error: table secret_kv");
        assert_eq!(code, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body.0["error"], GENERIC_INTERNAL_ERR_MSG);
    }

    #[test]
    fn poster_query_rejects_traversal_and_oversized_title() {
        let valid_colon_title = PosterQuery {
            task_id: "task-1".into(),
            rel_path: "B: The Beginning (2018)".into(),
            title: "B: The Beginning".into(),
            ..Default::default()
        };
        assert!(validate_poster_query(&valid_colon_title).is_ok());

        let traversal = PosterQuery {
            task_id: "task-1".into(),
            rel_path: "../../etc/passwd".into(),
            ..Default::default()
        };
        assert_eq!(
            validate_poster_query(&traversal).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );

        let long_title = PosterQuery {
            title: "t".repeat(MAX_CATALOG_TITLE_BYTES + 1),
            ..Default::default()
        };
        assert_eq!(
            validate_poster_query(&long_title).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
    }
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "../tests/media_catalog.rs"]
mod tests;
