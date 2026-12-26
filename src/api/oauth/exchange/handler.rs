use super::parse::parse_manual_oauth_code_and_state;
use super::token::{finish_oauth_exchange, OAuthExchangeError};
use crate::api::config::{redact_account, resolve_oauth_draft_secrets};
use crate::api::oauth::state::{
    prune_oauth_states, validate_oauth_redirect_uri, validate_oauth_text_field,
    MAX_OAUTH_CREDENTIAL_LEN, MAX_OAUTH_STATES,
};
use crate::api::{bad_request_err, err_resp, internal_err, ApiResult, ApiState};
use crate::models::{GoogleAccount, OAuthAppDraft};
use axum::{extract::State, http::StatusCode, Json};
use chrono::Utc;
use serde::Deserialize;

#[derive(Deserialize)]
pub(in super::super) struct ManualCodeExchangeReq {
    pub code_or_url: String,
    pub draft: Option<OAuthAppDraft>,
    #[serde(default)]
    pub state: Option<String>,
}

pub(in super::super) async fn exchange_oauth_code_manual(
    State(st): State<ApiState>,
    Json(req): Json<ManualCodeExchangeReq>,
) -> ApiResult<GoogleAccount> {
    let raw = req.code_or_url.trim();
    let (extracted_code, extracted_state) = parse_manual_oauth_code_and_state(raw)?;
    let body_state = req
        .state
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let (Some(url_state), Some(req_state)) = (extracted_state.as_deref(), body_state) {
        if url_state != req_state {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                "OAuth state 参数不匹配，请重新发起授权",
            ));
        }
    }
    let effective_state = extracted_state.as_deref().or(body_state);

    let pending_draft = effective_state.and_then(|state_key| {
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
    } else {
        draft.redirect_uri = draft.redirect_uri.trim().to_string();
    }
    if draft.client_id.trim().is_empty() || draft.client_secret.trim().is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "请先填写 Google OAuth Client ID 与 Client Secret（或选择复用已有 OAuth 账号凭证）",
        ));
    }
    validate_oauth_redirect_uri(&draft.redirect_uri).map_err(bad_request_err)?;
    validate_oauth_text_field("client_id", &draft.client_id, MAX_OAUTH_CREDENTIAL_LEN)
        .map_err(bad_request_err)?;
    validate_oauth_text_field(
        "client_secret",
        &draft.client_secret,
        MAX_OAUTH_CREDENTIAL_LEN,
    )
    .map_err(bad_request_err)?;
    let acc = finish_oauth_exchange(&st, &draft, &extracted_code)
        .await
        .map_err(OAuthExchangeError::into_api_error)?;
    Ok(Json(redact_account(acc)))
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::api::oauth::state::PendingOAuthState;
    use crate::api::test_support::build_test_api_state;
    use crate::models::AppConfig;

    #[tokio::test]
    async fn manual_exchange_rejects_empty_input_and_missing_credentials_and_consumes_state() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let state = build_test_api_state(tmp.path(), &AppConfig::default());

        // Blank code_or_url returns 400 immediately.
        let err = exchange_oauth_code_manual(
            State(state.clone()),
            Json(ManualCodeExchangeReq {
                code_or_url: "   ".into(),
                draft: None,
                state: None,
            }),
        )
        .await
        .expect_err("blank code_or_url must fail with 400");
        assert_eq!(err.0, StatusCode::BAD_REQUEST);

        // Pending state with blank client credentials is consumed and returns 400.
        state.oauth_states.lock().insert(
            "pending-blank-creds".into(),
            PendingOAuthState {
                draft: OAuthAppDraft::default(),
                created_at: Utc::now(),
            },
        );
        let err = exchange_oauth_code_manual(
            State(state.clone()),
            Json(ManualCodeExchangeReq {
                code_or_url: "raw-code-123".into(),
                draft: Some(OAuthAppDraft {
                    account_remark: "Override Remark".into(),
                    ..Default::default()
                }),
                state: Some("  pending-blank-creds  ".into()),
            }),
        )
        .await
        .expect_err("missing credentials must fail with 400");
        assert_eq!(err.0, StatusCode::BAD_REQUEST);
        assert!(!state
            .oauth_states
            .lock()
            .contains_key("pending-blank-creds"));
    }

    #[tokio::test]
    async fn manual_exchange_rejects_mismatched_url_and_body_state_without_consuming_either() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let state = build_test_api_state(tmp.path(), &AppConfig::default());
        let now = Utc::now();
        {
            let mut states = state.oauth_states.lock();
            states.insert(
                "state-from-url".into(),
                PendingOAuthState {
                    draft: OAuthAppDraft::default(),
                    created_at: now,
                },
            );
            states.insert(
                "state-from-body".into(),
                PendingOAuthState {
                    draft: OAuthAppDraft::default(),
                    created_at: now,
                },
            );
        }

        let err = exchange_oauth_code_manual(
            State(state.clone()),
            Json(ManualCodeExchangeReq {
                code_or_url: "https://example.com/cb?code=abc&state=state-from-url".into(),
                draft: None,
                state: Some("state-from-body".into()),
            }),
        )
        .await
        .expect_err("mismatched URL and body state must fail closed with 400");
        assert_eq!(err.0, StatusCode::BAD_REQUEST);

        let states = state.oauth_states.lock();
        assert!(states.contains_key("state-from-url"));
        assert!(states.contains_key("state-from-body"));
    }

    #[tokio::test]
    async fn manual_exchange_rejects_unsafe_redirect_uri_before_outbound_call() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let state = build_test_api_state(tmp.path(), &AppConfig::default());

        let err = exchange_oauth_code_manual(
            State(state),
            Json(ManualCodeExchangeReq {
                code_or_url: "raw-auth-code".into(),
                draft: Some(OAuthAppDraft {
                    client_id: "cid-1".into(),
                    client_secret: "sec-1".into(),
                    redirect_uri: "javascript:alert(1)".into(),
                    ..Default::default()
                }),
                state: None,
            }),
        )
        .await
        .expect_err("unsafe redirect_uri must fail with 400");
        assert_eq!(err.0, StatusCode::BAD_REQUEST);
    }
}
