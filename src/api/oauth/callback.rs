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
const MAX_REFLECTED_OAUTH_ERROR_CHARS: usize = 256;

fn truncate_oauth_error(input: &str) -> String {
    let mut out = String::new();
    for (idx, ch) in input.chars().enumerate() {
        if idx >= MAX_REFLECTED_OAUTH_ERROR_CHARS {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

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
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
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
                "code" if query.code.trim().is_empty() && !v.trim().is_empty() => {
                    query.code = v.into_owned();
                }
                "state" if query.state.trim().is_empty() && !v.trim().is_empty() => {
                    query.state = v.into_owned();
                }
                "error" if query.error.trim().is_empty() && !v.trim().is_empty() => {
                    query.error = v.into_owned();
                }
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
    let error = q.error.trim();
    if !error.is_empty() {
        let bounded_error = truncate_oauth_error(error);
        return oauth_callback_html_response(
            StatusCode::OK,
            format!(
                "<html><head><meta charset='utf-8'></head><body style='font-family:sans-serif;padding:40px'><h2>Google 授权被拒绝: {}</h2><a href='/'>返回控制台</a></body></html>",
                escape_html(&bounded_error)
            ),
        );
    }
    let code = q.code.trim();
    if code.is_empty() {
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
    match finish_oauth_exchange(&st, &draft, code).await {
        Ok(acc) => oauth_callback_html_response(
            StatusCode::OK,
            render_oauth_success_html(is_reauth, &acc.name, &acc.email),
        ),
        Err(e) => oauth_callback_html_response(
            StatusCode::OK,
            format!(
                "<html><head><meta charset='utf-8'></head><body style='font-family:sans-serif;padding:40px'><h2>OAuth 令牌交换失败</h2><pre>{}</pre><a href='/'>返回控制台重试</a></body></html>",
                escape_html(&e.public_message())
            ),
        ),
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::api::oauth::state::{PendingOAuthState, OAUTH_STATE_TTL_SECS};
    use crate::api::test_support::build_test_api_state;
    use crate::models::{AppConfig, OAuthAppDraft};
    use axum::http::{Method, Uri};

    #[test]
    fn normalized_oauth_callback_path_filters_invalid_and_root_uris() {
        assert_eq!(normalized_oauth_callback_path(""), None);
        assert_eq!(normalized_oauth_callback_path("   "), None);
        assert_eq!(normalized_oauth_callback_path("not-a-url"), None);
        assert_eq!(
            normalized_oauth_callback_path("ftp://example.com/callback"),
            None
        );
        assert_eq!(normalized_oauth_callback_path("https://example.com"), None);
        assert_eq!(normalized_oauth_callback_path("https://example.com/"), None);
        assert_eq!(
            normalized_oauth_callback_path("  https://example.com/api/auth/callback/// "),
            Some("/api/auth/callback".to_string())
        );
    }

    #[test]
    fn parse_oauth_callback_query_decodes_known_fields_and_preserves_first_non_empty() {
        let empty = parse_oauth_callback_query(None);
        assert!(empty.code.is_empty());
        assert!(empty.state.is_empty());
        assert!(empty.error.is_empty());

        let parsed = parse_oauth_callback_query(Some(
            "foo=1&code=%20&code=4%2Fabc+def&code=&state=st-9&state=st-other&error=access_denied",
        ));
        assert_eq!(parsed.code, "4/abc def");
        assert_eq!(parsed.state, "st-9");
        assert_eq!(parsed.error, "access_denied");
    }

    #[tokio::test]
    async fn handle_oauth_callback_whitespace_code_preserves_pending_state_and_sets_headers() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let state = build_test_api_state(tmp.path(), &AppConfig::default());
        state.oauth_states.lock().insert(
            "keep-me".into(),
            PendingOAuthState {
                draft: OAuthAppDraft::default(),
                created_at: Utc::now(),
            },
        );

        let resp = handle_oauth_callback(
            State(state.clone()),
            Query(OAuthCallbackQuery {
                code: "   ".into(),
                state: "keep-me".into(),
                error: "   ".into(),
            }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            resp.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        assert_eq!(
            resp.headers()
                .get(header::REFERRER_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some("no-referrer")
        );
        assert!(state.oauth_states.lock().contains_key("keep-me"));
    }

    #[tokio::test]
    async fn dynamic_oauth_callback_ignores_non_get_default_path_empty_query_and_expired_state() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.server.oauth_redirect_uri = "https://panel.example.com/api/auth/callback".into();
        let state = build_test_api_state(tmp.path(), &cfg);

        // Non-GET requests must never be intercepted.
        let post_uri: Uri = "/api/auth/callback?error=denied".parse().unwrap();
        assert!(
            maybe_handle_dynamic_oauth_callback(&state, &Method::POST, &post_uri)
                .await
                .is_none()
        );

        // Default callback path is handled by static routes, not dynamic fallback.
        let default_uri: Uri = "/api/oauth/callback/?error=denied".parse().unwrap();
        assert!(
            maybe_handle_dynamic_oauth_callback(&state, &Method::GET, &default_uri)
                .await
                .is_none()
        );

        // Matching path with no OAuth query parameters must not be intercepted.
        let no_params_uri: Uri = "/api/auth/callback?foo=bar".parse().unwrap();
        assert!(
            maybe_handle_dynamic_oauth_callback(&state, &Method::GET, &no_params_uri)
                .await
                .is_none()
        );

        // Expired pending state for a custom unconfigured path must not match.
        let expired_draft = OAuthAppDraft {
            redirect_uri: "https://panel.example.com/custom/expired-cb".into(),
            ..Default::default()
        };
        state.oauth_states.lock().insert(
            "expired-dyn".into(),
            PendingOAuthState {
                draft: expired_draft,
                created_at: Utc::now() - chrono::Duration::seconds(OAUTH_STATE_TTL_SECS + 5),
            },
        );
        let expired_uri: Uri = "/custom/expired-cb?code=c1&state=expired-dyn"
            .parse()
            .unwrap();
        assert!(
            maybe_handle_dynamic_oauth_callback(&state, &Method::GET, &expired_uri)
                .await
                .is_none()
        );

        // Trailing slash on configured custom callback path still routes to the callback handler.
        let trailing_uri: Uri = "/api/auth/callback/?error=access_denied".parse().unwrap();
        let resp = maybe_handle_dynamic_oauth_callback(&state, &Method::GET, &trailing_uri)
            .await
            .expect("trailing slash dynamic callback should match");
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn handle_oauth_callback_bounds_reflected_error_length() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let state = build_test_api_state(tmp.path(), &AppConfig::default());
        let oversized_error = "e".repeat(MAX_REFLECTED_OAUTH_ERROR_CHARS + 100);

        let resp = handle_oauth_callback(
            State(state),
            Query(OAuthCallbackQuery {
                code: String::new(),
                state: String::new(),
                error: oversized_error.clone(),
            }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let body = String::from_utf8_lossy(&bytes);
        assert!(body.contains("..."));
        assert!(!body.contains(&oversized_error));
    }
}
