use super::config::{
    merge_preserved_headers, target_origin_matches, telegram_origin_matches, wechat_origin_matches,
};
use super::{
    bad_request_err, default_true_fn, err_resp, fm_err, internal_err, ApiResult, ApiState,
};
use crate::engine::SyncCoordinator;
use crate::filemanager;
use crate::integrations::{
    reverse_map_emby_path, transpile_standard_to_rich_html, validate_telegram_template_draft,
    EmbyManualRefreshOptions, EmbyTestResult, IntegrationDispatcher, MoviePilotTestResult,
    TelegramTemplateValidationResult,
};
use crate::models::*;
use crate::strm::CloudUrlCodec;
use axum::{
    body::to_bytes,
    extract::{FromRequest, Multipart, Query, Request, State},
    http::{header, StatusCode},
    response::IntoResponse,
    routing::post,
    Json, Router,
};
use chrono::Local;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route("/emby/test", post(test_emby_connection))
        .route("/emby/force-refresh", post(emby_force_refresh))
        .route("/moviepilot/test", post(test_moviepilot_connection))
        .route(
            "/moviepilot/sync-templates",
            post(sync_moviepilot_templates),
        )
        .route("/moviepilot/test-parse", post(test_moviepilot_parse))
        .route("/test/rclone", post(test_rclone_target))
        .route(
            "/actions/rclone-full-refresh",
            post(action_rclone_full_refresh),
        )
        .route(
            "/actions/sync-all-incremental",
            post(action_sync_all_incremental),
        )
        .route("/test/alist", post(test_alist_target))
        .route("/test/mount-check", post(test_mount_rule))
        .route("/test/notify", post(test_message_notify))
        .route(
            "/telegram/template/validate",
            post(validate_telegram_template),
        )
        .route(
            "/telegram/template/transpile",
            post(transpile_telegram_template),
        )
        .route("/telegram/template/test", post(test_telegram_template))
        .route("/test/outbound-webhook", post(test_outbound_webhook))
        .route("/test/regex-preview", post(preview_regex_rules))
}

pub(super) fn public_router() -> Router<ApiState> {
    Router::new().route("/api/webhook/emby", post(handle_emby_inbound_webhook))
}

async fn test_emby_connection(
    State(st): State<ApiState>,
    Json(mut srv): Json<EmbyServerConfig>,
) -> ApiResult<EmbyTestResult> {
    if srv.api_key.trim().is_empty() {
        if let Ok(existing) = st.coord.db.load_config() {
            if let Some(prev) = existing.emby_servers.iter().find(|e| e.id == srv.id) {
                if target_origin_matches(&srv.host, &prev.host) {
                    srv.api_key = prev.api_key.clone();
                }
            }
        }
    }
    let res = st
        .coord
        .dispatcher
        .test_emby_server(&srv)
        .await
        .map_err(bad_request_err)?;
    st.coord.emit_log(
        "SUCCESS",
        "EmbyTest",
        format!(
            "Emby '{}' 连接成功：{} v{}（共 {} 个媒体库）",
            srv.name,
            res.server_name,
            res.version,
            res.libraries.len()
        ),
    );
    Ok(Json(res))
}

fn hydrate_moviepilot_api_key(st: &ApiState, cfg: &mut MoviePilotConfig) {
    if cfg.clear_api_key {
        cfg.api_key.clear();
        return;
    }
    if cfg.api_key.trim().is_empty() {
        if let Ok(existing) = st.coord.db.load_config() {
            if target_origin_matches(&cfg.host, &existing.moviepilot.host) {
                cfg.api_key = existing.moviepilot.api_key;
            }
        }
    }
}

async fn test_moviepilot_connection(
    State(st): State<ApiState>,
    Json(mut cfg): Json<MoviePilotConfig>,
) -> ApiResult<MoviePilotTestResult> {
    hydrate_moviepilot_api_key(&st, &mut cfg);
    let res = st
        .coord
        .dispatcher
        .test_moviepilot_connection(&cfg)
        .await
        .map_err(bad_request_err)?;
    st.coord
        .emit_log("SUCCESS", "MoviePilot", res.message.clone());
    Ok(Json(res))
}

async fn sync_moviepilot_templates(
    State(st): State<ApiState>,
    Json(mut cfg): Json<MoviePilotConfig>,
) -> ApiResult<MoviePilotTestResult> {
    hydrate_moviepilot_api_key(&st, &mut cfg);
    let res = st
        .coord
        .dispatcher
        .test_moviepilot_connection(&cfg)
        .await
        .map_err(bad_request_err)?;
    st.coord.emit_log(
        "SUCCESS",
        "MoviePilot",
        format!("已同步 MoviePilot 命名模板：{}", res.message),
    );
    Ok(Json(res))
}

#[derive(Deserialize)]
struct TestMoviePilotParseReq {
    pub sample: String,
    #[serde(default)]
    pub media_kind: String,
    #[serde(default)]
    pub movie_rename_format: String,
    #[serde(default)]
    pub tv_rename_format: String,
}

const MAX_MOVIEPILOT_PARSE_SAMPLE_BYTES: usize = 2048;

async fn test_moviepilot_parse(
    Json(req): Json<TestMoviePilotParseReq>,
) -> ApiResult<MpTemplateParseResult> {
    let trimmed = req.sample.trim();
    if trimmed.is_empty() {
        return Err(bad_request_err("请输入待测试的文件名或路径"));
    }
    if req.sample.len() > MAX_MOVIEPILOT_PARSE_SAMPLE_BYTES {
        return Err(bad_request_err(format!(
            "待测试样本长度不能超过 {} 字节",
            MAX_MOVIEPILOT_PARSE_SAMPLE_BYTES
        )));
    }
    let res = parse_media_specs_with_templates(
        trimmed,
        &req.media_kind,
        &req.movie_rename_format,
        &req.tv_rename_format,
    );
    Ok(Json(res))
}

#[derive(Deserialize)]
struct EmbyForceRefreshReq {
    pub server_id: Option<String>,
    pub target_path: String,
    #[serde(default)]
    pub replace_all_metadata: bool,
    #[serde(default = "default_true_fn")]
    pub replace_all_images: bool,
    #[serde(default)]
    pub sync_external_subtitles: bool,
    #[serde(default)]
    pub extract_missing_media_info: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ResolvedManualEmbyPath {
    effective_path: String,
    rewritten_from: Option<&'static str>,
}

fn unwrap_quoted_path(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        trimmed[1..trimmed.len() - 1].trim()
    } else {
        trimmed
    }
}

fn strip_trailing_slashes(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed == "/" || trimmed == "\\" {
        return trimmed.to_string();
    }
    if trimmed.len() == 3
        && trimmed.as_bytes()[1] == b':'
        && matches!(trimmed.as_bytes()[2], b'/' | b'\\')
    {
        return trimmed.to_string();
    }
    let stripped = trimmed.trim_end_matches(['/', '\\']);
    if stripped.is_empty() && trimmed.starts_with('/') {
        "/".to_string()
    } else {
        stripped.to_string()
    }
}

fn normalize_match_path(path: &str) -> String {
    let replaced = path.trim().replace('\\', "/");
    let mut collapsed = String::with_capacity(replaced.len());
    let mut prev_slash = false;
    for ch in replaced.chars() {
        if ch == '/' {
            if !prev_slash {
                collapsed.push('/');
            }
            prev_slash = true;
        } else {
            collapsed.push(ch);
            prev_slash = false;
        }
    }
    strip_trailing_slashes(&collapsed)
}

fn strip_normalized_prefix<'a>(norm_path: &'a str, norm_prefix: &str) -> Option<&'a str> {
    if norm_prefix.is_empty() {
        return None;
    }
    if norm_path == norm_prefix {
        return Some("");
    }
    if norm_prefix == "/" {
        return norm_path.strip_prefix('/');
    }
    norm_path
        .strip_prefix(norm_prefix)
        .and_then(|rest| rest.strip_prefix('/'))
}

fn rewrite_video_ext_to_strm(rel: &str, strm_exts: &str) -> String {
    let Some(dot_idx) = rel.rfind('.') else {
        return rel.to_string();
    };
    let last_slash = rel.rfind(['/', '\\']);
    if last_slash.is_some_and(|slash_idx| dot_idx <= slash_idx + 1) {
        return rel.to_string();
    }
    let ext = &rel[dot_idx..];
    if ext.eq_ignore_ascii_case(".strm") {
        return rel.to_string();
    }
    let matches_video = strm_exts.split([';', ',']).any(|raw_ext| {
        let trimmed = raw_ext.trim();
        if trimmed.is_empty() {
            return false;
        }
        if trimmed.starts_with('.') {
            ext.eq_ignore_ascii_case(trimmed)
        } else {
            ext[1..].eq_ignore_ascii_case(trimmed)
        }
    });
    if matches_video {
        format!("{}.strm", &rel[..dot_idx])
    } else {
        rel.to_string()
    }
}

fn join_strm_target(
    strm_root: &Path,
    task_strm_output_dir: &str,
    rel: &str,
    strm_exts: &str,
) -> String {
    let base_trimmed = task_strm_output_dir.trim();
    let use_backslash = base_trimmed.contains('\\')
        && !base_trimmed.contains('/')
        && !base_trimmed.starts_with('/');
    let sep = if use_backslash { "\\" } else { "/" };
    let root_raw = strm_root.to_string_lossy();
    let root_norm = if use_backslash {
        root_raw.replace('/', "\\")
    } else {
        root_raw.replace('\\', "/")
    };
    let root_clean = strip_trailing_slashes(&root_norm);
    let rel_clean = rel.trim_matches(['/', '\\']);
    if rel_clean.is_empty() {
        return root_clean;
    }
    let rewritten_rel = rewrite_video_ext_to_strm(rel_clean, strm_exts);
    let rel_joined = if use_backslash {
        rewritten_rel.replace('/', "\\")
    } else {
        rewritten_rel.replace('\\', "/")
    };
    if root_clean == "/" || root_clean.ends_with(['/', '\\']) {
        format!("{}{}", root_clean, rel_joined)
    } else {
        format!("{}{}{}", root_clean, sep, rel_joined)
    }
}

fn is_http_url(input: &str) -> bool {
    let lower = input.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn collect_cloud_prefixes_for_mapping(
    drive_name: &str,
    mapping: &TaskFolderMapping,
    allow_root: bool,
) -> Vec<String> {
    let mut prefixes = Vec::new();
    let mut push_unique = |candidate: String| {
        if candidate.is_empty() || (!allow_root && candidate == "/") {
            return;
        }
        if !prefixes.contains(&candidate) {
            prefixes.push(candidate);
        }
    };
    let trimmed_cloud = mapping.cloud_path.trim();
    if !drive_name.trim().is_empty() {
        let full = SyncCoordinator::normalize_monitor_prefix(drive_name.trim(), trimmed_cloud);
        let drive_prefix = format!("/{}/", drive_name.trim());
        if let Some(rest) = full.strip_prefix(&drive_prefix) {
            push_unique(normalize_match_path(&format!("/{}", rest)));
        }
        push_unique(normalize_match_path(&full));
    }
    if !trimmed_cloud.is_empty() {
        let raw_norm = normalize_match_path(trimmed_cloud);
        if raw_norm.starts_with('/') {
            push_unique(raw_norm);
        } else {
            push_unique(normalize_match_path(&format!("/{}", raw_norm)));
        }
    } else if allow_root {
        push_unique("/".to_string());
    }
    prefixes
}

fn resolve_cloud_url_to_strm(
    raw_url: &str,
    tasks: &[SyncTask],
    drive_names: &HashMap<&str, &str>,
) -> Option<String> {
    let mut best: Option<(usize, bool, String)> = None;
    for task in tasks {
        if task.strm_mode != StrmMode::Cloud || task.strm_output_dir.trim().is_empty() {
            continue;
        }
        let codec = CloudUrlCodec::from_task(task);
        let Some(decoded_path) = codec.parse_cloud_path(raw_url) else {
            continue;
        };
        let decoded_norm = normalize_match_path(&decoded_path);

        let mut candidate_cloud_paths = Vec::new();
        let strip_prefix_norm = task.strm_strip_prefix.trim().replace('\\', "/");
        let strip_prefix = strip_prefix_norm.trim_matches('/');
        if !strip_prefix.is_empty() {
            let reconstructed = if decoded_norm == "/" {
                format!("/{}", strip_prefix)
            } else {
                format!("/{}{}", strip_prefix, decoded_norm)
            };
            candidate_cloud_paths.push(normalize_match_path(&reconstructed));
        }
        candidate_cloud_paths.push(decoded_norm);

        let drive_name = drive_names
            .get(task.drive_id.as_str())
            .copied()
            .unwrap_or("");
        let mut best_mapping: Option<(usize, String)> = None;
        for mapping in task.effective_mappings() {
            let strm_root = SyncCoordinator::resolve_mapping_strm_root(
                Path::new(task.strm_output_dir.trim()),
                &mapping.strm_sub_dir,
            );
            let prefixes = collect_cloud_prefixes_for_mapping(drive_name, &mapping, true);
            for cloud_candidate in &candidate_cloud_paths {
                for prefix in &prefixes {
                    if let Some(rel) = strip_normalized_prefix(cloud_candidate, prefix) {
                        let score = prefix.len();
                        if best_mapping
                            .as_ref()
                            .is_none_or(|(best_score, _)| score > *best_score)
                        {
                            let target = join_strm_target(
                                &strm_root,
                                &task.strm_output_dir,
                                rel,
                                &task.strm_exts,
                            );
                            best_mapping = Some((score, target));
                        }
                    }
                }
            }
        }
        if let Some((_, target)) = best_mapping {
            let score = codec.base_url.len() + codec.intermediate_prefix.len();
            let replace = match &best {
                None => true,
                Some((best_score, best_enabled, _)) => {
                    score > *best_score || (score == *best_score && task.enabled && !*best_enabled)
                }
            };
            if replace {
                best = Some((score, task.enabled, target));
            }
        }
    }
    best.map(|(_, _, target)| target)
}

fn resolve_manual_emby_refresh_path(
    raw_path: &str,
    tasks: &[SyncTask],
    drives: &[DriveRecord],
) -> ResolvedManualEmbyPath {
    let unwrapped = unwrap_quoted_path(raw_path);
    if unwrapped.is_empty() {
        return ResolvedManualEmbyPath {
            effective_path: String::new(),
            rewritten_from: None,
        };
    }

    let drive_names: HashMap<&str, &str> = drives
        .iter()
        .map(|d| (d.drive_id.as_str(), d.drive_name.as_str()))
        .collect();

    if is_http_url(unwrapped) {
        if let Some(target) = resolve_cloud_url_to_strm(unwrapped, tasks, &drive_names) {
            return ResolvedManualEmbyPath {
                effective_path: target,
                rewritten_from: Some("云端直链"),
            };
        }
        return ResolvedManualEmbyPath {
            effective_path: unwrapped.to_string(),
            rewritten_from: None,
        };
    }

    let clean_passthrough = strip_trailing_slashes(unwrapped);
    let norm_input = normalize_match_path(&clean_passthrough);

    // Preserve inputs already pointing inside any configured STRM output root.
    for task in tasks {
        if task.strm_output_dir.trim().is_empty() {
            continue;
        }
        for mapping in task.effective_mappings() {
            let strm_root = SyncCoordinator::resolve_mapping_strm_root(
                Path::new(task.strm_output_dir.trim()),
                &mapping.strm_sub_dir,
            );
            let norm_strm = normalize_match_path(&strm_root.to_string_lossy());
            if !norm_strm.is_empty()
                && norm_strm != "/"
                && strip_normalized_prefix(&norm_input, &norm_strm).is_some()
            {
                return ResolvedManualEmbyPath {
                    effective_path: clean_passthrough,
                    rewritten_from: None,
                };
            }
        }
    }

    // Match STRM-internal local mount paths using the longest configured mount root.
    let mut best_mount: Option<(usize, bool, String)> = None;
    for task in tasks {
        if task.strm_output_dir.trim().is_empty() {
            continue;
        }
        let drive_name = drive_names
            .get(task.drive_id.as_str())
            .copied()
            .unwrap_or("");
        for mapping in task.effective_mappings() {
            let mount_root =
                SyncCoordinator::resolve_mapping_mount_root(task, drive_name, &mapping);
            let norm_mount = normalize_match_path(&mount_root);
            if norm_mount.is_empty() || norm_mount == "/" {
                continue;
            }
            let strm_root = SyncCoordinator::resolve_mapping_strm_root(
                Path::new(task.strm_output_dir.trim()),
                &mapping.strm_sub_dir,
            );
            let norm_strm = normalize_match_path(&strm_root.to_string_lossy());
            if norm_strm.is_empty() || norm_strm == norm_mount {
                continue;
            }
            if let Some(rel) = strip_normalized_prefix(&norm_input, &norm_mount) {
                let score = norm_mount.len();
                let replace = match &best_mount {
                    None => true,
                    Some((best_score, best_enabled, _)) => {
                        score > *best_score
                            || (score == *best_score && task.enabled && !*best_enabled)
                    }
                };
                if replace {
                    best_mount = Some((
                        score,
                        task.enabled,
                        join_strm_target(&strm_root, &task.strm_output_dir, rel, &task.strm_exts),
                    ));
                }
            }
        }
    }
    if let Some((_, _, target)) = best_mount {
        return ResolvedManualEmbyPath {
            effective_path: target,
            rewritten_from: Some("挂载路径"),
        };
    }

    // Match non-root cloud paths against configured monitor prefixes.
    if norm_input.starts_with('/') {
        let mut best_cloud: Option<(usize, bool, String)> = None;
        for task in tasks {
            if task.strm_output_dir.trim().is_empty() {
                continue;
            }
            let drive_name = drive_names
                .get(task.drive_id.as_str())
                .copied()
                .unwrap_or("");
            for mapping in task.effective_mappings() {
                let strm_root = SyncCoordinator::resolve_mapping_strm_root(
                    Path::new(task.strm_output_dir.trim()),
                    &mapping.strm_sub_dir,
                );
                let prefixes = collect_cloud_prefixes_for_mapping(drive_name, &mapping, false);
                for prefix in prefixes {
                    if let Some(rel) = strip_normalized_prefix(&norm_input, &prefix) {
                        let score = prefix.len();
                        let replace = match &best_cloud {
                            None => true,
                            Some((best_score, best_enabled, _)) => {
                                score > *best_score
                                    || (score == *best_score && task.enabled && !*best_enabled)
                            }
                        };
                        if replace {
                            best_cloud = Some((
                                score,
                                task.enabled,
                                join_strm_target(
                                    &strm_root,
                                    &task.strm_output_dir,
                                    rel,
                                    &task.strm_exts,
                                ),
                            ));
                        }
                    }
                }
            }
        }
        if let Some((_, _, target)) = best_cloud {
            return ResolvedManualEmbyPath {
                effective_path: target,
                rewritten_from: Some("云端路径"),
            };
        }
    }

    ResolvedManualEmbyPath {
        effective_path: clean_passthrough,
        rewritten_from: None,
    }
}

async fn emby_force_refresh(
    State(st): State<ApiState>,
    Json(req): Json<EmbyForceRefreshReq>,
) -> ApiResult<serde_json::Value> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let tasks = st.coord.db.list_tasks().await.unwrap_or_default();
    let drives = st.coord.db.list_drives().await.unwrap_or_default();
    let raw_input = req.target_path.trim();
    let resolved = resolve_manual_emby_refresh_path(raw_input, &tasks, &drives);
    if is_http_url(&resolved.effective_path) && resolved.rewritten_from.is_none() {
        return Err(bad_request_err(anyhow::anyhow!(
            "无法将云端直链 URL 匹配到已配置的 Cloud STRM 任务，请检查任务的云端 Base URL、协议类型和附加路径配置: {}",
            resolved.effective_path
        )));
    }
    let report = st
        .coord
        .dispatcher
        .manual_force_refresh_emby_report(
            &cfg.emby_servers,
            req.server_id.as_deref().filter(|s| !s.is_empty()),
            &resolved.effective_path,
            EmbyManualRefreshOptions {
                replace_all_metadata: req.replace_all_metadata,
                replace_all_images: req.replace_all_images,
                sync_external_subtitles: req.sync_external_subtitles,
                extract_missing_media_info: req.extract_missing_media_info,
            },
        )
        .await
        .map_err(bad_request_err)?;
    let mut msgs = Vec::with_capacity(report.entries.len() + 1);
    for entry in &report.entries {
        let level = if entry.failed { "WARN" } else { "SUCCESS" };
        st.coord
            .emit_log(level, "EmbyForceRefresh", entry.message.clone());
        msgs.push(entry.message.clone());
    }
    if let Some(source_kind) = resolved.rewritten_from {
        let note = format!(
            "路径自动换算（{}）: {} -> {}",
            source_kind, raw_input, resolved.effective_path
        );
        st.coord.emit_log("INFO", "EmbyForceRefresh", note.clone());
        msgs.insert(0, note);
    }
    let failed_count = report.failed_count;
    let partial_failure = failed_count > 0;
    Ok(Json(json!({
        "results": msgs,
        "resolved_path": resolved.effective_path,
        "rewritten_from": resolved.rewritten_from,
        "failed_count": failed_count,
        "partial_failure": partial_failure
    })))
}

#[derive(Deserialize)]
struct EmbyWebhookQuery {
    #[serde(default)]
    token: String,
    #[serde(default)]
    server_id: String,
}

fn verify_emby_webhook_secret(configured_secret: &str, provided_token: &str) -> bool {
    let expected = configured_secret.trim();
    if expected.is_empty() || provided_token.is_empty() {
        return false;
    }
    constant_time_eq(provided_token.as_bytes(), expected.as_bytes())
}

fn is_emby_delete_excluded_with_case(
    local_p: &str,
    exclude_dirs: &str,
    case_insensitive: bool,
) -> bool {
    let clean_local = crate::path_utils::strip_windows_verbatim_prefix_str(local_p.trim());
    let norm_local = crate::path_utils::norm_slash_path_cow(&clean_local);
    if norm_local.is_empty() {
        return false;
    }
    let local_cmp = if case_insensitive {
        std::borrow::Cow::Owned(norm_local.to_lowercase())
    } else {
        norm_local
    };
    exclude_dirs
        .replace('；', ";")
        .split(';')
        .filter_map(|raw| {
            let clean_kw = crate::path_utils::strip_windows_verbatim_prefix_str(raw.trim());
            let norm_kw = crate::path_utils::norm_slash_path(&clean_kw);
            if norm_kw.is_empty() {
                None
            } else if case_insensitive {
                Some(norm_kw.to_lowercase())
            } else {
                Some(norm_kw)
            }
        })
        .any(|kw| local_cmp.contains(&kw))
}

fn is_emby_delete_excluded(local_p: &str, exclude_dirs: &str) -> bool {
    is_emby_delete_excluded_with_case(local_p, exclude_dirs, cfg!(windows))
}

#[cfg(test)]
fn collect_canonical_strm_roots(cfg: &AppConfig, tasks: &[SyncTask]) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut push_root = |raw: &Path| {
        if raw.as_os_str().is_empty() {
            return;
        }
        if let Ok(canon) = crate::path_utils::canonicalize_clean(raw) {
            if canon.is_dir() && !roots.iter().any(|r| crate::path_utils::path_eq(r, &canon)) {
                roots.push(canon);
            }
        }
    };
    let default_root = cfg.strm_defaults.default_strm_output_root.trim();
    if !default_root.is_empty() {
        push_root(Path::new(default_root));
    }
    for task in tasks {
        for root in crate::engine::SyncCoordinator::collect_task_strm_roots(task) {
            push_root(&root);
        }
    }
    roots
}

#[cfg(test)]
fn resolve_confined_strm_path(
    candidate: &Path,
    canonical_roots: &[PathBuf],
) -> Option<(PathBuf, PathBuf)> {
    let meta = std::fs::symlink_metadata(candidate).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return None;
    }
    let canonical_target = crate::path_utils::canonicalize_clean(candidate).ok()?;
    if !canonical_target.is_file() {
        return None;
    }
    let is_strm = canonical_target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("strm"))
        .unwrap_or(false);
    if !is_strm {
        return None;
    }
    let matched_root = canonical_roots
        .iter()
        .filter(|root| crate::path_utils::path_strictly_within(&canonical_target, root))
        .max_by_key(|root| root.components().count())?
        .clone();
    Some((matched_root, canonical_target))
}

const MAX_EMBY_WEBHOOK_JSON_BYTES: usize = 2 * 1024 * 1024;

fn normalize_uploaded_image_content_type(raw: Option<&str>) -> Option<&'static str> {
    let media = raw?.split(';').next()?.trim().to_ascii_lowercase();
    match media.as_str() {
        "image/jpeg" | "image/jpg" => Some("image/jpeg"),
        "image/png" => Some("image/png"),
        "image/webp" => Some("image/webp"),
        "image/gif" => Some("image/gif"),
        _ => None,
    }
}

async fn extract_emby_webhook_payload(
    st: &ApiState,
    req: Request,
) -> std::result::Result<(serde_json::Value, Option<(Vec<u8>, &'static str)>), StatusCode> {
    let is_multipart = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| {
            ct.trim_start()
                .to_ascii_lowercase()
                .starts_with("multipart/form-data")
        });

    if !is_multipart {
        let bytes = to_bytes(req.into_body(), MAX_EMBY_WEBHOOK_JSON_BYTES)
            .await
            .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
        let payload = serde_json::from_slice::<serde_json::Value>(&bytes)
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        return Ok((payload, None));
    }

    let mut multipart = Multipart::from_request(req, st)
        .await
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let mut payload: Option<serde_json::Value> = None;
    let mut uploaded_image: Option<(Vec<u8>, &'static str)> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|_| StatusCode::BAD_REQUEST)?
    {
        let field_name = field.name().unwrap_or_default().to_string();
        let field_ct = field.content_type().map(String::from);
        if field_name.eq_ignore_ascii_case("data") || field_name.eq_ignore_ascii_case("payload") {
            let bytes = field.bytes().await.map_err(|_| StatusCode::BAD_REQUEST)?;
            if bytes.len() > MAX_EMBY_WEBHOOK_JSON_BYTES {
                return Err(StatusCode::PAYLOAD_TOO_LARGE);
            }
            payload = Some(
                serde_json::from_slice::<serde_json::Value>(&bytes)
                    .map_err(|_| StatusCode::BAD_REQUEST)?,
            );
        } else if uploaded_image.is_none()
            && (field_name.eq_ignore_ascii_case("image")
                || normalize_uploaded_image_content_type(field_ct.as_deref()).is_some())
        {
            let bytes = field.bytes().await.map_err(|_| StatusCode::BAD_REQUEST)?;
            if !bytes.is_empty() && bytes.len() <= IntegrationDispatcher::MAX_EMBY_POSTER_BYTES {
                let ctype = normalize_uploaded_image_content_type(field_ct.as_deref())
                    .unwrap_or("image/jpeg");
                uploaded_image = Some((bytes.to_vec(), ctype));
            }
        }
    }

    let payload = payload.ok_or(StatusCode::BAD_REQUEST)?;
    Ok((payload, uploaded_image))
}

/// Symedia-style Inbound Emby Webhook Callback (`library.new` & `library.deleted`)
async fn handle_emby_inbound_webhook(
    State(st): State<ApiState>,
    Query(q): Query<EmbyWebhookQuery>,
    req: Request,
) -> impl IntoResponse {
    let cfg = match st.coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(
                "Emby webhook failed to load configuration; rejecting request fail-closed: {}",
                err
            );
            return StatusCode::SERVICE_UNAVAILABLE;
        }
    };
    if !verify_emby_webhook_secret(&cfg.emby_webhook.callback_secret, &q.token) {
        return StatusCode::FORBIDDEN;
    }

    let (payload, uploaded_image) = match extract_emby_webhook_payload(&st, req).await {
        Ok(extracted) => extracted,
        Err(status) => return status,
    };

    let event_name = payload
        .get("Event")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let item_name = payload
        .pointer("/Item/Name")
        .and_then(|v| v.as_str())
        .unwrap_or("未知媒体");
    let item_path = payload
        .pointer("/Item/Path")
        .and_then(|v| v.as_str())
        .unwrap_or_default();

    st.coord.emit_log(
        "INFO",
        "EmbyWebhook",
        format!(
            "收到 Emby 回调事件 '{}'：{} ({})",
            event_name, item_name, item_path
        ),
    );

    let server_id_hint = Some(q.server_id.trim()).filter(|s| !s.is_empty());

    if event_name == "library.new" && cfg.emby_webhook.push_library_new_to_notify {
        let public_link = crate::integrations::select_emby_public_link_for_webhook(
            &cfg.emby_servers,
            &payload,
            server_id_hint,
        );
        let (base_card, _, _) = crate::integrations::parse_emby_media_card_from_payload_with_mp(
            &payload,
            public_link,
            None,
            Some(&cfg.moviepilot),
        );
        let should_debounce = cfg.telegram.enabled
            && cfg.telegram.notify_emby_event
            && cfg.telegram.emby_aggregate_window_secs > 0
            && base_card.media_kind == "episode"
            && base_card.season_number.is_some()
            && !base_card.episode_numbers.is_empty();
        if should_debounce {
            st.coord
                .dispatcher
                .enqueue_deferred_emby_media_notification(
                    crate::integrations::DeferredEmbyBatchInput {
                        cfg: cfg.clone(),
                        proxy_client: st.coord.gdrive.get_client(),
                        card: base_card,
                        payload,
                        uploaded_image,
                        db: Some(st.coord.db.clone()),
                        blocking_fs_semaphore: Some(Arc::clone(&st.blocking_fs_semaphore)),
                        local_cover_timeout: None,
                        server_id_hint: server_id_hint.map(str::to_string),
                    },
                );
            st.coord.emit_log(
                "INFO",
                "EmbyWebhook",
                format!(
                    "Emby 入库通知已进入同季防抖聚合队列（窗口 {}s）",
                    cfg.telegram.emby_aggregate_window_secs.min(30)
                ),
            );
        } else {
            let local_roots =
                crate::integrations::resolve_emby_local_roots(Some(&st.coord.db), &cfg).await;
            let cover_opts = crate::integrations::EmbyCoverFetchOptions {
                poster_style: &cfg.telegram.emby_poster_style,
                tmdb_api_key: &cfg.telegram.tmdb_api_key,
                local_roots: &local_roots,
                moviepilot: Some(&cfg.moviepilot),
                blocking_fs_semaphore: Some(Arc::clone(&st.blocking_fs_semaphore)),
                local_cover_timeout: None,
            };
            let http_cli = if cfg.telegram.use_google_proxy {
                st.coord.gdrive.get_client()
            } else {
                st.coord.dispatcher.lan_client.clone()
            };
            let card = st
                .coord
                .dispatcher
                .enrich_emby_media_card_with_options(
                    &cfg.emby_servers,
                    &payload,
                    uploaded_image,
                    Some(&http_cli),
                    Some(&cover_opts),
                    server_id_hint,
                )
                .await;
            let results = st
                .coord
                .dispatcher
                .broadcast_emby_media_notification(&cfg, &st.coord.gdrive.get_client(), &card)
                .await;
            if !results.is_empty() {
                st.coord.emit_log(
                    "INFO",
                    "EmbyWebhook",
                    format!("Emby 入库通知派发结果：{}", results.join(" | ")),
                );
            }
        }
    } else if event_name.contains("deleted")
        && cfg.emby_webhook.sync_delete_enabled
        && !item_path.is_empty()
    {
        // Reverse map Emby path back to StrmFlow local STRM path across all enabled Emby servers.
        let hints =
            crate::integrations::extract_emby_webhook_server_hints(&payload, server_id_hint);
        if matches!(
            crate::integrations::resolve_emby_webhook_server(&cfg.emby_servers, hints),
            crate::integrations::EmbyServerResolution::ExplicitServerUnknown
        ) {
            st.coord.emit_log(
                "WARN",
                "EmbyDeleteSync",
                format!(
                    "已忽略未知或已停用服务器 '{}' 的 Emby 删除事件：{}",
                    server_id_hint.unwrap_or_default(),
                    item_path
                ),
            );
            return StatusCode::OK;
        }
        let local_p = reverse_map_emby_path(
            item_path,
            &cfg.emby_servers,
            hints.server_id_hint,
            hints.payload_server_id,
            hints.payload_server_name,
        );
        let excluded =
            is_emby_delete_excluded(&local_p, &cfg.emby_webhook.sync_delete_exclude_dirs);
        if !excluded {
            let pb = PathBuf::from(&local_p);
            let is_strm_candidate = pb
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("strm"))
                .unwrap_or(false);
            if is_strm_candidate {
                match st
                    .coord
                    .handle_emby_strm_delete(&cfg, &pb, &st.blocking_fs_semaphore)
                    .await
                {
                    Ok(crate::engine::EmbyDeleteOutcome::Deleted(canonical_strm)) => {
                        st.coord.emit_log(
                            "INFO",
                            "EmbyDeleteSync",
                            format!(
                                "已响应 Emby 删除事件清理本地 STRM：{}",
                                canonical_strm.display()
                            ),
                        );
                    }
                    Ok(crate::engine::EmbyDeleteOutcome::Rejected) => {
                        st.coord.emit_log(
                            "WARN",
                            "EmbyDeleteSync",
                            format!("已拒绝删除未落在配置 STRM 根目录内的路径：{}", local_p),
                        );
                    }
                    Ok(crate::engine::EmbyDeleteOutcome::SemaphoreClosed) => {
                        st.coord.emit_log(
                            "WARN",
                            "EmbyDeleteSync",
                            format!(
                                "文件系统并发队列已关闭，无法处理 Emby 删除事件：{}",
                                local_p
                            ),
                        );
                        return StatusCode::SERVICE_UNAVAILABLE;
                    }
                    Ok(crate::engine::EmbyDeleteOutcome::TimedOut { stage }) => {
                        st.coord.emit_log(
                            "WARN",
                            "EmbyDeleteSync",
                            format!("处理 Emby 删除事件超时（阶段 {}）：{}", stage, local_p),
                        );
                        return StatusCode::SERVICE_UNAVAILABLE;
                    }
                    Ok(crate::engine::EmbyDeleteOutcome::ShuttingDown) => {
                        st.coord.emit_log(
                            "WARN",
                            "EmbyDeleteSync",
                            format!("服务正在关闭，已中止 Emby 删除事件：{}", local_p),
                        );
                        return StatusCode::SERVICE_UNAVAILABLE;
                    }
                    Ok(crate::engine::EmbyDeleteOutcome::IoError { operation, message }) => {
                        st.coord.emit_log(
                            "ERROR",
                            "EmbyDeleteSync",
                            format!(
                                "处理 Emby 删除事件时发生文件系统 I/O 错误（{}，{}）：{}",
                                operation, local_p, message
                            ),
                        );
                        return StatusCode::INTERNAL_SERVER_ERROR;
                    }
                    Ok(
                        crate::engine::EmbyDeleteOutcome::CircuitBreakerTriggered { .. }
                        | crate::engine::EmbyDeleteOutcome::NotFound,
                    ) => {}
                    Err(err) => {
                        st.coord.emit_log(
                            "ERROR",
                            "EmbyDeleteSync",
                            format!("处理 Emby 删除事件失败（{}）：{}", local_p, err),
                        );
                        return StatusCode::SERVICE_UNAVAILABLE;
                    }
                }
            }
        }
    }

    StatusCode::OK
}

async fn test_rclone_target(
    State(st): State<ApiState>,
    Json(mut target): Json<RcloneTarget>,
) -> ApiResult<serde_json::Value> {
    if target.clear_password {
        target.password.clear();
    } else if target.password.trim().is_empty() {
        if let Ok(existing) = st.coord.db.load_config() {
            if let Some(prev) = existing.rclone_targets.iter().find(|e| e.id == target.id) {
                if target_origin_matches(&target.host, &prev.host) {
                    target.password = prev.password.clone();
                }
            }
        }
    }
    let msg = st
        .coord
        .dispatcher
        .test_or_full_refresh_rclone(&target, false)
        .await
        .map_err(bad_request_err)?;
    st.coord.emit_log("SUCCESS", "RcloneTest", msg.clone());
    Ok(Json(json!({ "message": msg })))
}

async fn action_rclone_full_refresh(State(st): State<ApiState>) -> ApiResult<serde_json::Value> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let results = st
        .coord
        .dispatcher
        .full_refresh_rclone_targets(&cfg.rclone_targets)
        .await;
    if results.is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "未配置任何已启用的 Rclone 实例",
        ));
    }
    for r in &results {
        st.coord.emit_log("INFO", "QuickAction", r.clone());
    }
    Ok(Json(json!({ "results": results })))
}

async fn action_sync_all_incremental(State(st): State<ApiState>) -> ApiResult<serde_json::Value> {
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "Server is shutting down",
        ));
    }
    let drives = st.coord.db.list_drives().await.map_err(internal_err)?;
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "Server is shutting down",
        ));
    }
    let drives_to_sync: Vec<String> = drives
        .into_iter()
        .filter(|d| !d.start_page_token.is_empty())
        .map(|d| d.drive_id)
        .collect();
    let triggered = drives_to_sync.len();
    if triggered > 0 {
        let coord = st.coord.clone();
        let sem = Arc::clone(&st.sync_all_semaphore);
        let mut shutdown_rx = st.shutdown_rx.clone();
        let spawned = st.spawn_background_task(async move {
            let mut drive_tasks = tokio::task::JoinSet::new();
            for did in drives_to_sync {
                if *shutdown_rx.borrow() || coord.is_shutting_down() {
                    break;
                }
                let permit = tokio::select! {
                    biased;
                    _ = crate::engine::wait_for_shutdown(&mut shutdown_rx) => break,
                    res = Arc::clone(&sem).acquire_owned() => match res {
                        Ok(permit) => permit,
                        Err(_) => break,
                    }
                };
                if *shutdown_rx.borrow() || coord.is_shutting_down() {
                    drop(permit);
                    break;
                }
                let coord = coord.clone();
                drive_tasks.spawn(async move {
                    let _permit = permit;
                    if let Err(err) = coord
                        .run_drive_incremental_sync(&did, "QuickActionSyncAll", false)
                        .await
                    {
                        tracing::error!(
                            component = "sync_all",
                            kind = "drive_sync",
                            drive_id = %did,
                            error = %err,
                            "Quick action sync-all incremental sync failed"
                        );
                        crate::metrics::record_background_error("sync_all", "drive_sync");
                        coord.emit_log(
                            "ERROR",
                            "QuickActionSyncAll",
                            format!("一键增量同步异常 ({}): {}", did, err),
                        );
                    }
                });
            }
            while let Some(res) = drive_tasks.join_next().await {
                crate::metrics::record_join_result("sync_all", res, Some(&coord));
            }
        });
        if !spawned {
            return Err(err_resp(
                StatusCode::SERVICE_UNAVAILABLE,
                "Server is shutting down",
            ));
        }
    }
    Ok(Json(json!({
        "triggered_drives": triggered,
        "message": format!("已触发 {} 个网盘底座执行增量游标追赶", triggered)
    })))
}

async fn test_alist_target(
    State(st): State<ApiState>,
    Json(mut target): Json<AlistTarget>,
) -> ApiResult<serde_json::Value> {
    if target.token.trim().is_empty() {
        if let Ok(existing) = st.coord.db.load_config() {
            if let Some(prev) = existing.alist_targets.iter().find(|e| e.id == target.id) {
                if target_origin_matches(&target.host, &prev.host) {
                    target.token = prev.token.clone();
                }
            }
        }
    }
    let msg = st
        .coord
        .dispatcher
        .test_alist(&target)
        .await
        .map_err(bad_request_err)?;
    st.coord.emit_log("SUCCESS", "AlistTest", msg.clone());
    Ok(Json(json!({ "message": msg })))
}

async fn test_mount_rule(
    State(st): State<ApiState>,
    Json(rule): Json<CloudStatusRule>,
) -> ApiResult<serde_json::Value> {
    let policy = filemanager::MountSignFilePolicy::from_coordinator(&st.coord);
    let msg = st
        .coord
        .dispatcher
        .check_mount_rule_with_policy(&rule, policy)
        .await
        .map_err(fm_err)?;
    st.coord.emit_log("SUCCESS", "MountProbe", msg.clone());
    Ok(Json(json!({ "message": msg })))
}

#[derive(Deserialize)]
struct TestNotifyReq {
    pub channel: String, // "telegram" | "wechat" | "custom"
    pub config: AppConfig,
}

async fn test_message_notify(
    State(st): State<ApiState>,
    Json(mut req): Json<TestNotifyReq>,
) -> ApiResult<serde_json::Value> {
    if let Ok(existing) = st.coord.db.load_config() {
        if telegram_origin_matches(
            &req.config.telegram.api_base_url,
            &existing.telegram.api_base_url,
        ) && req.config.telegram.bot_token.trim().is_empty()
        {
            req.config.telegram.bot_token = existing.telegram.bot_token;
        }
        if wechat_origin_matches(&req.config.wechat.proxy_url, &existing.wechat.proxy_url) {
            if req.config.wechat.appsecret.trim().is_empty() {
                req.config.wechat.appsecret = existing.wechat.appsecret;
            }
            if req.config.wechat.bot_webhook_key.trim().is_empty() {
                req.config.wechat.bot_webhook_key = existing.wechat.bot_webhook_key;
            }
        }
        if target_origin_matches(&req.config.custom_notify.url, &existing.custom_notify.url) {
            merge_preserved_headers(
                &mut req.config.custom_notify.headers,
                &existing.custom_notify.headers,
            );
        }
    }
    let title = "StrmFlow 通知管道连通性测试";
    let content = format!(
        "这是一条来自 StrmFlow 控制台的测试通知。\n时间：{}",
        Local::now().format("%Y-%m-%d %H:%M:%S")
    );
    let msg = match req.channel.as_str() {
        "telegram" => {
            let cli = if req.config.telegram.use_google_proxy {
                st.coord.gdrive.get_client()
            } else {
                st.coord.dispatcher.lan_client.clone()
            };
            st.coord
                .dispatcher
                .send_telegram_test(&cli, &req.config.telegram, title, &content)
                .await
                .map_err(bad_request_err)?
        }
        "wechat" => st
            .coord
            .dispatcher
            .send_wechat_test(&req.config.wechat, title, &content)
            .await
            .map_err(bad_request_err)?,
        _ => st
            .coord
            .dispatcher
            .send_custom_notify(&req.config.custom_notify, title, &content)
            .await
            .map_err(bad_request_err)?,
    };
    st.coord.emit_log("SUCCESS", "NotifyTest", msg.clone());
    Ok(Json(json!({ "message": msg })))
}

#[derive(Deserialize)]
struct ValidateTelegramTemplateReq {
    pub event: String,
    #[serde(default)]
    pub preset: String,
    #[serde(default)]
    pub standard_template: String,
    #[serde(default)]
    pub rich_html: String,
}

async fn validate_telegram_template(
    Json(req): Json<ValidateTelegramTemplateReq>,
) -> ApiResult<TelegramTemplateValidationResult> {
    let res = validate_telegram_template_draft(
        &req.event,
        &req.preset,
        &req.standard_template,
        &req.rich_html,
    );
    Ok(Json(res))
}

#[derive(Deserialize)]
struct TranspileTelegramTemplateReq {
    pub event: String,
    #[serde(default)]
    pub standard_template: String,
}

async fn transpile_telegram_template(
    Json(req): Json<TranspileTelegramTemplateReq>,
) -> ApiResult<serde_json::Value> {
    let rich_html = transpile_standard_to_rich_html(&req.event, &req.standard_template);
    Ok(Json(json!({ "rich_html": rich_html })))
}

#[derive(Deserialize)]
struct TestTelegramTemplateReq {
    pub event: String,
    #[serde(default)]
    pub scenario: String,
    #[serde(default)]
    pub mode: Option<String>,
    pub telegram: TelegramChannelConfig,
}

async fn test_telegram_template(
    State(st): State<ApiState>,
    Json(mut req): Json<TestTelegramTemplateReq>,
) -> ApiResult<serde_json::Value> {
    if let Ok(existing) = st.coord.db.load_config() {
        if telegram_origin_matches(&req.telegram.api_base_url, &existing.telegram.api_base_url)
            && req.telegram.bot_token.trim().is_empty()
        {
            req.telegram.bot_token = existing.telegram.bot_token;
        }
        if req.telegram.clear_tmdb_api_key {
            req.telegram.tmdb_api_key.clear();
        } else if req.telegram.tmdb_api_key.trim().is_empty() {
            req.telegram.tmdb_api_key = existing.telegram.tmdb_api_key;
        }
    }
    let cli = if req.telegram.use_google_proxy {
        st.coord.gdrive.get_client()
    } else {
        st.coord.dispatcher.lan_client.clone()
    };
    let msg = st
        .coord
        .dispatcher
        .send_telegram_studio_test(
            &cli,
            &req.telegram,
            &req.event,
            &req.scenario,
            req.mode.as_deref(),
        )
        .await
        .map_err(bad_request_err)?;
    st.coord
        .emit_log("SUCCESS", "TelegramStudioTest", msg.clone());
    Ok(Json(json!({ "message": msg })))
}

#[derive(Deserialize)]
struct TestOutboundWebhookReq {
    pub hook: OutboundWebhookConfig,
    pub test_path: String,
    #[serde(default = "default_create_action")]
    pub action: String,
}
fn default_create_action() -> String {
    "create".to_string()
}

async fn test_outbound_webhook(
    State(st): State<ApiState>,
    Json(req): Json<TestOutboundWebhookReq>,
) -> ApiResult<serde_json::Value> {
    st.coord
        .dispatcher
        .validate_outbound_url(req.hook.url.trim())
        .map_err(bad_request_err)?;
    let mut hook = req.hook;
    if hook.clear_secret {
        hook.secret.clear();
    }
    if let Ok(existing) = st.coord.db.load_config() {
        if let Some(prev) = existing.outbound_webhooks.iter().find(|e| e.id == hook.id) {
            if target_origin_matches(&hook.url, &prev.url) {
                if !hook.clear_secret && hook.secret.trim().is_empty() {
                    hook.secret = prev.secret.clone();
                }
                merge_preserved_headers(&mut hook.headers, &prev.headers);
            }
        }
    }
    hook.enabled = true;
    let ev = DownstreamChangeEvent {
        action: req.action,
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: req.test_path.clone(),
        local_path: req.test_path,
        file_size: 1_073_741_824,
    };
    let logs = st
        .coord
        .dispatcher
        .test_outbound_webhooks(&[hook], "Manual-Test", "test_drive", &[ev], &[])
        .await;
    for l in &logs {
        st.coord.emit_log("INFO", "WebhookTest", l.clone());
    }
    Ok(Json(json!({ "results": logs })))
}

#[derive(Deserialize)]
struct RegexPreviewReq {
    pub sample_path: String,
    #[serde(default)]
    pub shared_rules: Vec<RegexMappingRule>,
    #[serde(default)]
    pub rules: Vec<RegexMappingRule>,
    #[serde(default)]
    pub prefix_rules: Vec<PathRule>,
}

async fn preview_regex_rules(Json(req): Json<RegexPreviewReq>) -> ApiResult<serde_json::Value> {
    for (idx, r) in req.shared_rules.iter().chain(req.rules.iter()).enumerate() {
        if !r.regex.trim().is_empty() {
            if let Err(e) = regex::Regex::new(r.regex.trim()) {
                return Err(err_resp(
                    StatusCode::BAD_REQUEST,
                    format!("第 {} 条正则表达式语法错误: {}", idx + 1, e),
                ));
            }
        }
    }
    let (out, matched) = IntegrationDispatcher::apply_combined_mappings(
        &req.sample_path,
        &req.shared_rules,
        &req.rules,
        &req.prefix_rules,
    );
    Ok(Json(json!({
        "output_path": out,
        "matched": matched
    })))
}

#[cfg(test)]
mod manual_refresh_path_tests {
    use super::*;

    fn sample_drive(id: &str, name: &str) -> DriveRecord {
        DriveRecord {
            drive_id: id.into(),
            account_id: "acc1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: name.into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        }
    }

    fn base_task(id: &str, drive_id: &str, cloud_path: &str, mount: &str, strm: &str) -> SyncTask {
        SyncTask {
            id: id.into(),
            name: id.into(),
            enabled: true,
            drive_id: drive_id.into(),
            cloud_monitor_path: cloud_path.into(),
            cloud_monitor_folder_id: String::new(),
            local_mount_root: mount.into(),
            strm_output_dir: strm.into(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: true,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 0,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Local,
            cloud_link_type: CloudLinkType::Cd2,
            cloud_base_url: String::new(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv;.mp4;.ts".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: true,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo;.jpg;.ass;.srt".into(),
            max_meta_size_mb: 100,
            oversized_meta_approval_enabled: true,
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: ".nfo;.ass".into(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: true,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: "idle".into(),
        }
    }

    #[test]
    fn test_resolve_mount_dir_and_video_and_subtitle_paths() {
        let drives = vec![sample_drive("drv_done", "完结动漫")];
        let tasks = vec![base_task(
            "t_done",
            "drv_done",
            "/完结动漫",
            "/mnt/media/完结动漫",
            "/mnt2/strm/完结动漫",
        )];

        let dir_res = resolve_manual_emby_refresh_path(
            "/mnt/media/完结动漫/2025/启示录酒店 (2025)/",
            &tasks,
            &drives,
        );
        assert_eq!(
            dir_res.effective_path,
            "/mnt2/strm/完结动漫/2025/启示录酒店 (2025)"
        );
        assert_eq!(dir_res.rewritten_from, Some("挂载路径"));

        let vid_res = resolve_manual_emby_refresh_path(
            "\"/mnt/media/完结动漫/2025/启示录酒店 (2025)/S01E01.MKV\"",
            &tasks,
            &drives,
        );
        assert_eq!(
            vid_res.effective_path,
            "/mnt2/strm/完结动漫/2025/启示录酒店 (2025)/S01E01.strm"
        );
        assert_eq!(vid_res.rewritten_from, Some("挂载路径"));

        let sub_res = resolve_manual_emby_refresh_path(
            "/mnt/media/完结动漫/2025/启示录酒店 (2025)/S01E01.zh.ass",
            &tasks,
            &drives,
        );
        assert_eq!(
            sub_res.effective_path,
            "/mnt2/strm/完结动漫/2025/启示录酒店 (2025)/S01E01.zh.ass"
        );
        assert_eq!(sub_res.rewritten_from, Some("挂载路径"));
    }

    #[test]
    fn test_resolve_cloud_path_and_cloud_url_and_multi_folder_mapping() {
        let drives = vec![sample_drive("drv_gd", "gdshare0301")];
        let mut cloud_task = base_task(
            "t_cloud",
            "drv_gd",
            "/EMBY/EMBY/Anime",
            "/Y/Anime",
            "/E/Anime",
        );
        cloud_task.strm_mode = StrmMode::Cloud;
        cloud_task.cloud_link_type = CloudLinkType::Alist;
        cloud_task.cloud_base_url = "https://cdn.example.com".into();
        cloud_task.cloud_url_suffix = "/d".into();
        cloud_task.strm_strip_prefix = "/gdshare0301".into();

        let mut multi_task = base_task("t_multi", "drv_gd", "/", "/mnt/media", "/mnt2/strm");
        multi_task.folder_mappings = vec![TaskFolderMapping {
            cloud_path: "/EMBY/EMBY/Anime/Special".into(),
            cloud_folder_id: String::new(),
            strm_sub_dir: "Special".into(),
            local_mount_path: "/Y/Anime/Special".into(),
        }];

        let tasks = vec![cloud_task, multi_task];

        let cloud_res = resolve_manual_emby_refresh_path(
            "/gdshare0301/EMBY/EMBY/Anime/葬送的芙莉莲/",
            &tasks,
            &drives,
        );
        assert_eq!(cloud_res.effective_path, "/E/Anime/葬送的芙莉莲");
        assert_eq!(cloud_res.rewritten_from, Some("云端路径"));

        let longest_mount =
            resolve_manual_emby_refresh_path("/Y/Anime/Special/OVA/ep1.mp4", &tasks, &drives);
        assert_eq!(
            longest_mount.effective_path,
            "/mnt2/strm/Special/OVA/ep1.strm"
        );
        assert_eq!(longest_mount.rewritten_from, Some("挂载路径"));

        let url_res = resolve_manual_emby_refresh_path(
            "https://cdn.example.com/d/EMBY/EMBY/Anime/%E8%91%AC%E9%80%81%E7%9A%84%E8%8A%99%E8%8E%89%E8%8E%B2/ep01.mkv?sign=abc",
            &tasks,
            &drives,
        );
        assert_eq!(url_res.effective_path, "/E/Anime/葬送的芙莉莲/ep01.strm");
        assert_eq!(url_res.rewritten_from, Some("云端直链"));
    }

    #[test]
    fn test_preserve_existing_strm_and_unrelated_emby_paths() {
        let drives = vec![sample_drive("drv_root", "MyDrive")];
        let tasks = vec![base_task("t_root", "drv_root", "/", "/mnt/gd", "/mnt/strm")];

        let strm_res = resolve_manual_emby_refresh_path("/mnt/strm/Show (2025)/", &tasks, &drives);
        assert_eq!(strm_res.effective_path, "/mnt/strm/Show (2025)");
        assert_eq!(strm_res.rewritten_from, None);

        let emby_res =
            resolve_manual_emby_refresh_path("/media/emby/Movies/Inception/", &tasks, &drives);
        assert_eq!(emby_res.effective_path, "/media/emby/Movies/Inception");
        assert_eq!(emby_res.rewritten_from, None);
    }

    #[test]
    fn test_resolve_manual_emby_refresh_path_round_trips_all_cloud_link_types() {
        use crate::strm::build_strm_content;

        let drives = vec![sample_drive("drv_gd", "gdshare0301")];
        let full_cloud = "/gdshare0301/EMBY/Anime/工作细胞 #01?特别篇/S01E01 [2160p].mkv";
        let rel = "工作细胞 #01?特别篇/S01E01 [2160p].mkv";
        let expected_strm = "/E/Anime/工作细胞 #01?特别篇/S01E01 [2160p].strm";

        let configs = [
            (
                CloudLinkType::Cd2,
                "http://192.168.1.10:19798",
                "",
                "/gdshare0301",
            ),
            (
                CloudLinkType::Cd2,
                "http://192.168.1.10:19798",
                "/custom-cd2/static/",
                "/gdshare0301",
            ),
            (
                CloudLinkType::Alist,
                "https://alist.example.com",
                "",
                "/gdshare0301",
            ),
            (
                CloudLinkType::Alist,
                "https://alist.example.com",
                "/p/raw/",
                "",
            ),
            (
                CloudLinkType::FastembyRedia,
                "http://10.0.0.5:9025",
                "/api/v1/drive/gd_helper",
                "/gdshare0301",
            ),
            (
                CloudLinkType::Custom,
                "https://cdn.example.com",
                "/media/stream",
                "/gdshare0301",
            ),
        ];

        for (link_type, base_url, suffix, strip_prefix) in configs {
            let mut task = base_task("t_cloud", "drv_gd", "/EMBY/Anime", "/Y/Anime", "/E/Anime");
            task.strm_mode = StrmMode::Cloud;
            task.cloud_link_type = link_type;
            task.cloud_base_url = base_url.into();
            task.cloud_url_suffix = suffix.into();
            task.strm_strip_prefix = strip_prefix.into();

            let generated_url = build_strm_content(&task, full_cloud, rel);
            let res = resolve_manual_emby_refresh_path(&generated_url, &[task.clone()], &drives);
            assert_eq!(
                res.effective_path, expected_strm,
                "failed round-trip for {:?} suffix={}",
                link_type, suffix
            );
            assert_eq!(res.rewritten_from, Some("云端直链"));

            // Query and fragment parameters appended to pasted URLs remain compatible.
            let with_query = format!("{}?sign=tok123#t=10", generated_url);
            let res_q = resolve_manual_emby_refresh_path(&with_query, &[task], &drives);
            assert_eq!(res_q.effective_path, expected_strm);
            assert_eq!(res_q.rewritten_from, Some("云端直链"));
        }
    }
}

#[cfg(test)]
mod moviepilot_parse_tests {
    use super::*;

    #[tokio::test]
    async fn test_moviepilot_parse_rejects_empty_and_oversized_samples() {
        let empty_err = test_moviepilot_parse(Json(TestMoviePilotParseReq {
            sample: "   ".to_string(),
            media_kind: String::new(),
            movie_rename_format: String::new(),
            tv_rename_format: String::new(),
        }))
        .await
        .expect_err("empty sample should be rejected");
        assert_eq!(empty_err.0, StatusCode::BAD_REQUEST);

        let oversized_err = test_moviepilot_parse(Json(TestMoviePilotParseReq {
            sample: "a".repeat(MAX_MOVIEPILOT_PARSE_SAMPLE_BYTES + 1),
            media_kind: "movie".to_string(),
            movie_rename_format: "{{title}} ({{year}}){{fileExt}}".to_string(),
            tv_rename_format: String::new(),
        }))
        .await
        .expect_err("oversized sample should be rejected");
        assert_eq!(oversized_err.0, StatusCode::BAD_REQUEST);

        let boundary_ok = test_moviepilot_parse(Json(TestMoviePilotParseReq {
            sample: format!(
                "{} 1080p.mkv",
                "a".repeat(MAX_MOVIEPILOT_PARSE_SAMPLE_BYTES - 10)
            ),
            media_kind: "movie".to_string(),
            movie_rename_format: String::new(),
            tv_rename_format: String::new(),
        }))
        .await
        .expect("2048-byte sample should succeed");
        assert_eq!(boundary_ok.0.specs.resolution, "1080p");
    }
}

#[cfg(test)]
#[path = "tests/integrations.rs"]
mod tests;
