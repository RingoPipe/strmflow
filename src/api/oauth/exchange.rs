use super::state::{prune_oauth_states, MAX_OAUTH_STATES};
use crate::api::config::{redact_account, resolve_oauth_draft_secrets};
use crate::api::{bad_request_err, err_resp, internal_err, ApiResult, ApiState};
use crate::models::{GoogleAccount, GoogleAuthType, OAuthAppDraft};
use axum::{extract::State, http::StatusCode, Json};
use chrono::Utc;
use serde::Deserialize;
use uuid::Uuid;

#[derive(Deserialize)]
pub(super) struct ManualCodeExchangeReq {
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

pub(super) fn parse_manual_oauth_code_and_state(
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

pub(super) async fn exchange_oauth_code_manual(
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

pub(super) fn scope_has_drive_write(
    scope_str: &str,
    scope_mode: &str,
    custom_scopes: &[String],
) -> bool {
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

pub(super) fn apply_oauth_exchange_to_account(
    existing: Option<GoogleAccount>,
    draft: &OAuthAppDraft,
    refresh: String,
    granted_scope: String,
) -> GoogleAccount {
    let effective_scope = if granted_scope.trim().is_empty() && !draft.custom_scopes.is_empty() {
        crate::gdrive::resolve_oauth_scopes(&draft.scope_mode, &draft.custom_scopes)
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

pub(super) enum OAuthExchangeError {
    Client(anyhow::Error),
    Internal(anyhow::Error),
}

impl OAuthExchangeError {
    pub(super) fn message(&self) -> String {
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

pub(super) async fn finish_oauth_exchange(
    st: &ApiState,
    draft: &OAuthAppDraft,
    code: &str,
) -> Result<GoogleAccount, OAuthExchangeError> {
    let (_access, refresh, granted_scope) = st
        .coord
        .gdrive
        .auth()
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
    if let Ok(email) = st.coord.gdrive.auth().fetch_account_email(&acc).await {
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
