use super::config::{redact_account, resolve_oauth_draft_secrets};
use super::{bad_request_err, err_resp, internal_err, ApiResult, ApiState};
use crate::gdrive::GoogleDriveHub;
use crate::models::*;
use axum::{
    extract::{Query, State},
    http::{header, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use uuid::Uuid;

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route("/oauth/url", post(generate_oauth_url))
        .route("/oauth/exchange", post(exchange_oauth_code_manual))
}

pub(super) fn public_router() -> Router<ApiState> {
    Router::new()
        .route("/api/oauth/callback", get(handle_oauth_callback))
        .route("/api/oauth/callback/", get(handle_oauth_callback))
}

const OAUTH_STATE_TTL_SECS: i64 = 10 * 60;
const MAX_OAUTH_STATES: usize = 128;

#[derive(Debug, Clone)]
pub struct PendingOAuthState {
    pub draft: OAuthAppDraft,
    pub created_at: chrono::DateTime<Utc>,
}

impl PendingOAuthState {
    fn is_expired(&self, now: chrono::DateTime<Utc>) -> bool {
        now.signed_duration_since(self.created_at)
            >= chrono::Duration::seconds(OAUTH_STATE_TTL_SECS)
    }
}

fn prune_oauth_states(
    states: &mut HashMap<String, PendingOAuthState>,
    now: chrono::DateTime<Utc>,
    max_entries: usize,
) {
    states.retain(|_, entry| !entry.is_expired(now));
    while states.len() > max_entries {
        let Some(oldest_key) = states
            .iter()
            .min_by(|(k1, v1), (k2, v2)| v1.created_at.cmp(&v2.created_at).then_with(|| k1.cmp(k2)))
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        states.remove(&oldest_key);
    }
}

fn insert_oauth_state(
    states: &mut HashMap<String, PendingOAuthState>,
    state_token: String,
    draft: OAuthAppDraft,
    now: chrono::DateTime<Utc>,
) {
    let target_cap = if states.contains_key(&state_token) {
        MAX_OAUTH_STATES
    } else {
        MAX_OAUTH_STATES.saturating_sub(1)
    };
    prune_oauth_states(states, now, target_cap);
    states.insert(
        state_token,
        PendingOAuthState {
            draft,
            created_at: now,
        },
    );
}

// ---------------- OAuth Online Authorization Studio ----------------
async fn generate_oauth_url(
    State(st): State<ApiState>,
    Json(draft): Json<OAuthAppDraft>,
) -> ApiResult<serde_json::Value> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let mut draft = resolve_oauth_draft_secrets(&st, draft, &cfg.oauth_draft).await;
    if draft.redirect_uri.trim().is_empty() {
        if !cfg.server.oauth_redirect_uri.trim().is_empty() {
            draft.redirect_uri = cfg.server.oauth_redirect_uri.trim().to_string();
        } else if !cfg.oauth_draft.redirect_uri.trim().is_empty() {
            draft.redirect_uri = cfg.oauth_draft.redirect_uri.trim().to_string();
        }
    }
    if draft.client_id.trim().is_empty() || draft.client_secret.trim().is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "请先填写 Google OAuth Client ID 与 Client Secret（或选择复用已有 OAuth 账号凭证）",
        ));
    }
    let is_reauth = !draft.target_account_id.trim().is_empty();
    // Only persist global draft for normal "Add new OAuth account" flow; never pollute it with target_account_id
    if !is_reauth {
        let draft_to_save = draft.clone();
        st.coord
            .db
            .update_config(move |live| {
                live.oauth_draft = draft_to_save;
                Ok(())
            })
            .await
            .map_err(internal_err)?;
    }

    let state_token = Uuid::new_v4().simple().to_string();
    let now = Utc::now();
    {
        let mut states = st.oauth_states.lock();
        insert_oauth_state(&mut states, state_token.clone(), draft.clone(), now);
    }

    let resolved_scope =
        GoogleDriveHub::resolve_oauth_scopes(&draft.scope_mode, &draft.custom_scopes);
    let url = GoogleDriveHub::build_oauth_authorize_url_with_options(
        &draft.client_id,
        &draft.redirect_uri,
        &draft.scope_mode,
        &draft.custom_scopes,
        &draft.login_hint,
        &state_token,
    )
    .map_err(internal_err)?;

    st.coord.emit_log(
        "INFO",
        "OAuth",
        if is_reauth {
            format!(
                "已为账号 {} 生成原位重新授权链接 (scopes={})",
                draft.target_account_id, resolved_scope
            )
        } else {
            format!(
                "已生成 Google OAuth 在线授权跳转链接 (scope={})",
                draft.scope_mode
            )
        },
    );
    Ok(Json(json!({
        "url": url,
        "state": state_token,
        "resolved_scope": resolved_scope
    })))
}

#[derive(Deserialize)]
struct OAuthCallbackQuery {
    #[serde(default)]
    code: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    error: String,
}

const OAUTH_CALLBACK_CSP: &str =
    "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; frame-ancestors 'none'";

fn escape_html(input: &str) -> String {
    let mut escaped = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#x27;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

fn oauth_callback_html_response(status: StatusCode, body: impl Into<String>) -> Response {
    (
        status,
        [
            (header::CONTENT_SECURITY_POLICY, OAUTH_CALLBACK_CSP),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        Html(body.into()),
    )
        .into_response()
}

fn render_oauth_success_html(is_reauth: bool, name: &str, email: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset='utf-8'><meta http-equiv=\"refresh\" content=\"2;url=/\"><title>授权成功</title></head>
            <body style='font-family:system-ui;background:#09090b;color:#f4f4f5;display:flex;align-items:center;justify-content:center;height:100vh;margin:0'>
              <div style='background:#18181b;border:1px solid #27272a;padding:32px;border-radius:16px;max-width:440px;text-align:center'>
                <h2 style='margin:0 0 8px;font-size:18px'>{}</h2>
                <p style='color:#a1a1aa;font-size:13px;margin:0 0 20px'>{}：<b>{}</b> ({})</p>
                <a href='/' style='display:inline-block;background:#4f46e5;color:#fff;text-decoration:none;padding:10px 24px;border-radius:8px;font-size:13px'>正在自动返回 StrmFlow 控制台...</a>
              </div>
            </body></html>",
        if is_reauth {
            "Google 重新授权成功"
        } else {
            "Google 在线授权成功"
        },
        if is_reauth {
            "已原位更新账号权限与令牌"
        } else {
            "已保存账号"
        },
        escape_html(name),
        escape_html(email)
    )
}

fn normalized_oauth_callback_path(raw_uri: &str) -> Option<String> {
    let trimmed = raw_uri.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let normalized = parsed.path().trim_end_matches('/');
    if normalized.is_empty() {
        return None;
    }
    Some(normalized.to_string())
}

fn parse_oauth_callback_query(raw_query: Option<&str>) -> OAuthCallbackQuery {
    let mut query = OAuthCallbackQuery {
        code: String::new(),
        state: String::new(),
        error: String::new(),
    };
    if let Some(qs) = raw_query {
        for (k, v) in url::form_urlencoded::parse(qs.as_bytes()) {
            match k.as_ref() {
                "code" => query.code = v.into_owned(),
                "state" => query.state = v.into_owned(),
                "error" => query.error = v.into_owned(),
                _ => {}
            }
        }
    }
    query
}

/// Dynamically routes an unmatched GET request to the OAuth callback handler when
/// its path matches either the globally configured `server.oauth_redirect_uri` or an
/// active pending OAuth state's `redirect_uri` (for example `/api/auth/callback`).
pub(super) async fn maybe_handle_dynamic_oauth_callback(
    st: &ApiState,
    method: &axum::http::Method,
    uri: &axum::http::Uri,
) -> Option<Response> {
    if method != axum::http::Method::GET {
        return None;
    }
    let request_path = uri.path().trim_end_matches('/');
    if request_path.is_empty() || request_path == "/api/oauth/callback" {
        return None;
    }

    let q = parse_oauth_callback_query(uri.query());
    if q.code.is_empty() && q.state.is_empty() && q.error.is_empty() {
        return None;
    }

    let now = Utc::now();
    let matched_pending = {
        let mut states = st.oauth_states.lock();
        prune_oauth_states(&mut states, now, MAX_OAUTH_STATES);
        let state_key = q.state.trim();
        !state_key.is_empty()
            && states.get(state_key).is_some_and(|pending| {
                normalized_oauth_callback_path(&pending.draft.redirect_uri).as_deref()
                    == Some(request_path)
            })
    };

    let matched_configured = matched_pending
        || st
            .coord
            .db
            .load_config()
            .ok()
            .and_then(|cfg| normalized_oauth_callback_path(&cfg.server.oauth_redirect_uri))
            .as_deref()
            == Some(request_path);

    if !matched_configured {
        return None;
    }

    Some(handle_oauth_callback(State(st.clone()), Query(q)).await)
}

async fn handle_oauth_callback(
    State(st): State<ApiState>,
    Query(q): Query<OAuthCallbackQuery>,
) -> Response {
    if !q.error.is_empty() {
        return oauth_callback_html_response(
            StatusCode::OK,
            format!(
                "<html><head><meta charset='utf-8'></head><body style='font-family:sans-serif;padding:40px'><h2>Google 授权被拒绝: {}</h2><a href='/'>返回控制台</a></body></html>",
                escape_html(&q.error)
            ),
        );
    }
    if q.code.is_empty() {
        return oauth_callback_html_response(
            StatusCode::BAD_REQUEST,
            "<html><head><meta charset='utf-8'></head><body style='font-family:sans-serif;padding:40px'><h2>缺少授权码 code 参数</h2><a href='/'>返回控制台</a></body></html>",
        );
    }

    let state_key = q.state.trim();
    if state_key.is_empty() {
        return oauth_callback_html_response(
            StatusCode::BAD_REQUEST,
            "<html><head><meta charset='utf-8'></head><body style='font-family:sans-serif;padding:40px'><h2>无效或缺少 OAuth state 参数</h2><p>请返回 StrmFlow 控制台重新发起授权。</p><a href='/'>返回控制台</a></body></html>",
        );
    }

    let now = Utc::now();
    let pending = {
        let mut states = st.oauth_states.lock();
        prune_oauth_states(&mut states, now, MAX_OAUTH_STATES);
        states.remove(state_key)
    };

    let Some(pending) = pending else {
        return oauth_callback_html_response(
            StatusCode::BAD_REQUEST,
            "<html><head><meta charset='utf-8'></head><body style='font-family:sans-serif;padding:40px'><h2>OAuth 授权状态无效、已过期或已被使用</h2><p>请返回 StrmFlow 控制台重新发起授权。</p><a href='/'>返回控制台</a></body></html>",
        );
    };
    let draft = pending.draft;

    let is_reauth = !draft.target_account_id.trim().is_empty();
    match finish_oauth_exchange(&st, &draft, &q.code).await {
        Ok(acc) => oauth_callback_html_response(
            StatusCode::OK,
            render_oauth_success_html(is_reauth, &acc.name, &acc.email),
        ),
        Err(e) => oauth_callback_html_response(
            StatusCode::OK,
            format!(
                "<html><head><meta charset='utf-8'></head><body style='font-family:sans-serif;padding:40px'><h2>OAuth 令牌交换失败</h2><pre>{}</pre><a href='/'>返回控制台重试</a></body></html>",
                escape_html(&e.message())
            ),
        ),
    }
}

#[derive(Deserialize)]
struct ManualCodeExchangeReq {
    pub code_or_url: String,
    pub draft: Option<OAuthAppDraft>,
    #[serde(default)]
    pub state: Option<String>,
}

fn has_http_scheme(input: &str) -> bool {
    input
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
        || input
            .get(..8)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
}

fn extract_oauth_code_and_state<'a, I>(
    pairs: I,
) -> Result<(String, Option<String>), (StatusCode, Json<serde_json::Value>)>
where
    I: IntoIterator<Item = (std::borrow::Cow<'a, str>, std::borrow::Cow<'a, str>)>,
{
    let mut code: Option<String> = None;
    let mut state: Option<String> = None;
    for (k, v) in pairs {
        if k == "code" && code.is_none() {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                code = Some(trimmed.to_string());
            }
        } else if k == "state" && state.is_none() {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                state = Some(trimmed.to_string());
            }
        }
    }
    let code =
        code.ok_or_else(|| err_resp(StatusCode::BAD_REQUEST, "回调 URL 中未找到 code= 参数"))?;
    Ok((code, state))
}

fn parse_manual_oauth_code_and_state(
    raw: &str,
) -> Result<(String, Option<String>), (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "请提供授权码或回调 URL"));
    }

    if has_http_scheme(trimmed) {
        let u = url::Url::parse(trimmed).map_err(bad_request_err)?;
        return extract_oauth_code_and_state(u.query_pairs());
    }

    let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
    if let Some((_, query)) = without_fragment.split_once('?') {
        return extract_oauth_code_and_state(url::form_urlencoded::parse(query.as_bytes()));
    }

    if without_fragment
        .split('&')
        .any(|segment| segment.starts_with("code="))
    {
        return extract_oauth_code_and_state(url::form_urlencoded::parse(
            without_fragment.as_bytes(),
        ));
    }

    Ok((trimmed.to_string(), None))
}

async fn exchange_oauth_code_manual(
    State(st): State<ApiState>,
    Json(req): Json<ManualCodeExchangeReq>,
) -> ApiResult<GoogleAccount> {
    let raw = req.code_or_url.trim();
    let (extracted_code, extracted_state) = parse_manual_oauth_code_and_state(raw)?;
    let effective_state = extracted_state.or_else(|| {
        req.state
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    });

    let pending_draft = effective_state.as_deref().and_then(|state_key| {
        let now = Utc::now();
        let mut states = st.oauth_states.lock();
        prune_oauth_states(&mut states, now, MAX_OAUTH_STATES);
        states.remove(state_key).map(|p| p.draft)
    });

    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let existing_draft = cfg.oauth_draft;
    let mut draft = if let Some(mut pd) = pending_draft {
        if let Some(req_remark) = req
            .draft
            .as_ref()
            .map(|d| d.account_remark.trim())
            .filter(|s| !s.is_empty())
        {
            pd.account_remark = req_remark.to_string();
        }
        pd
    } else {
        match req.draft {
            Some(d) => resolve_oauth_draft_secrets(&st, d, &existing_draft).await,
            None => existing_draft.clone(),
        }
    };
    if draft.redirect_uri.trim().is_empty() {
        if !cfg.server.oauth_redirect_uri.trim().is_empty() {
            draft.redirect_uri = cfg.server.oauth_redirect_uri.trim().to_string();
        } else if !existing_draft.redirect_uri.trim().is_empty() {
            draft.redirect_uri = existing_draft.redirect_uri.trim().to_string();
        }
    }
    if draft.client_id.trim().is_empty() || draft.client_secret.trim().is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "请先填写 Google OAuth Client ID 与 Client Secret（或选择复用已有 OAuth 账号凭证）",
        ));
    }
    let acc = finish_oauth_exchange(&st, &draft, &extracted_code)
        .await
        .map_err(OAuthExchangeError::into_api_error)?;
    Ok(Json(redact_account(acc)))
}

fn scope_has_drive_write(scope_str: &str, scope_mode: &str, custom_scopes: &[String]) -> bool {
    let has_full_drive = |s: &str| {
        s.split_whitespace()
            .any(|tok| tok.eq_ignore_ascii_case("https://www.googleapis.com/auth/drive"))
    };
    if !scope_str.trim().is_empty() {
        return has_full_drive(scope_str);
    }
    if !custom_scopes.is_empty() {
        return custom_scopes.iter().any(|s| has_full_drive(s));
    }
    matches!(scope_mode, "readwrite" | "full_admin_all")
}

fn apply_oauth_exchange_to_account(
    existing: Option<GoogleAccount>,
    draft: &OAuthAppDraft,
    refresh: String,
    granted_scope: String,
) -> GoogleAccount {
    let effective_scope = if granted_scope.trim().is_empty() && !draft.custom_scopes.is_empty() {
        GoogleDriveHub::resolve_oauth_scopes(&draft.scope_mode, &draft.custom_scopes)
    } else {
        granted_scope
    };
    let read_only_lock =
        !scope_has_drive_write(&effective_scope, &draft.scope_mode, &draft.custom_scopes);

    if let Some(mut prev) = existing {
        if !draft.account_remark.trim().is_empty() {
            prev.name = draft.account_remark.trim().to_string();
        }
        prev.auth_type = GoogleAuthType::OAuth;
        prev.client_id = draft.client_id.trim().to_string();
        prev.client_secret = draft.client_secret.trim().to_string();
        prev.refresh_token = refresh;
        prev.oauth_scopes = effective_scope;
        prev.read_only_lock = read_only_lock;
        return prev;
    }

    GoogleAccount {
        id: Uuid::new_v4().to_string(),
        name: if draft.account_remark.trim().is_empty() {
            "Google 授权账号".to_string()
        } else {
            draft.account_remark.trim().to_string()
        },
        email: String::new(),
        auth_type: GoogleAuthType::OAuth,
        client_id: draft.client_id.trim().to_string(),
        client_secret: draft.client_secret.trim().to_string(),
        refresh_token: refresh,
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: effective_scope,
        qps_limit: None,
        enabled: true,
        read_only_lock,
        created_at: Utc::now(),
    }
}

enum OAuthExchangeError {
    Client(anyhow::Error),
    Internal(anyhow::Error),
}

impl OAuthExchangeError {
    fn message(&self) -> String {
        match self {
            Self::Client(e) | Self::Internal(e) => e.to_string(),
        }
    }

    fn into_api_error(self) -> (StatusCode, Json<serde_json::Value>) {
        match self {
            Self::Client(e) => bad_request_err(e),
            Self::Internal(e) => internal_err(e),
        }
    }
}

async fn finish_oauth_exchange(
    st: &ApiState,
    draft: &OAuthAppDraft,
    code: &str,
) -> Result<GoogleAccount, OAuthExchangeError> {
    let (_access, refresh, granted_scope) = st
        .coord
        .gdrive
        .exchange_oauth_code(
            &draft.client_id,
            &draft.client_secret,
            &draft.redirect_uri,
            code,
        )
        .await
        .map_err(OAuthExchangeError::Client)?;

    let target_id = draft.target_account_id.trim();
    let existing = if !target_id.is_empty() {
        st.coord
            .db
            .get_account(target_id)
            .await
            .map_err(OAuthExchangeError::Internal)?
            .filter(|a| !a.is_service_account())
    } else {
        None
    };
    let is_reauth = existing.is_some();

    let mut acc = apply_oauth_exchange_to_account(existing, draft, refresh, granted_scope);
    if let Ok(email) = st.coord.gdrive.fetch_account_email(&acc).await {
        if !email.trim().is_empty() {
            acc.email = email;
        }
    }
    st.coord
        .db
        .upsert_account(&acc)
        .await
        .map_err(OAuthExchangeError::Internal)?;
    st.coord.gdrive.invalidate_account_cache(&acc.id);
    st.coord.emit_log(
        "SUCCESS",
        "OAuth",
        if is_reauth {
            format!(
                "在线重新授权完成，账号 '{}' ({}) 权限与令牌已原位更新",
                acc.name, acc.email
            )
        } else {
            format!("在线授权完成，账号 '{}' ({}) 已落库", acc.name, acc.email)
        },
    );
    Ok(acc)
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "tests/oauth.rs"]
mod tests;
