use super::exchange::finish_oauth_exchange;
use super::state::{prune_oauth_states, MAX_OAUTH_STATES};
use crate::api::ApiState;
use axum::{
    extract::{Query, State},
    http::{header, StatusCode},
    response::{Html, IntoResponse, Response},
};
use chrono::Utc;
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) struct OAuthCallbackQuery {
    #[serde(default)]
    code: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    error: String,
}

pub(super) const OAUTH_CALLBACK_CSP: &str =
    "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; frame-ancestors 'none'";

pub(super) fn escape_html(input: &str) -> String {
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

pub(super) fn oauth_callback_html_response(
    status: StatusCode,
    body: impl Into<String>,
) -> Response {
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

pub(super) fn render_oauth_success_html(is_reauth: bool, name: &str, email: &str) -> String {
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
pub(in crate::api) async fn maybe_handle_dynamic_oauth_callback(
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

pub(super) async fn handle_oauth_callback(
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
