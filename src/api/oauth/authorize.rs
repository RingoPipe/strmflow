use super::state::{
    generate_oauth_state_token, insert_oauth_state, validate_oauth_redirect_uri,
    validate_oauth_text_field, MAX_OAUTH_CREDENTIAL_LEN, MAX_OAUTH_LOGIN_HINT_LEN,
};
use crate::api::config::resolve_oauth_draft_secrets;
use crate::api::{bad_request_err, err_resp, internal_err, ApiResult, ApiState};
use crate::models::OAuthAppDraft;
use axum::{extract::State, http::StatusCode, Json};
use chrono::Utc;
use serde_json::json;

// OAuth Online Authorization Studio
pub(super) async fn generate_oauth_url(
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
    validate_oauth_text_field("login_hint", &draft.login_hint, MAX_OAUTH_LOGIN_HINT_LEN)
        .map_err(bad_request_err)?;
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

    let state_token = generate_oauth_state_token();
    let resolved_scope =
        crate::gdrive::resolve_oauth_scopes(&draft.scope_mode, &draft.custom_scopes);
    // Build the authorization URL before recording state so URL errors cannot leak pending entries.
    let url = crate::gdrive::build_oauth_authorize_url_with_options(
        &draft.client_id,
        &draft.redirect_uri,
        &draft.scope_mode,
        &draft.custom_scopes,
        &draft.login_hint,
        &state_token,
    )
    .map_err(internal_err)?;

    let log_msg = if is_reauth {
        format!(
            "已为账号 {} 生成原位重新授权链接 (scopes={})",
            draft.target_account_id, resolved_scope
        )
    } else {
        format!(
            "已生成 Google OAuth 在线授权跳转链接 (scope={})",
            draft.scope_mode
        )
    };
    let now = Utc::now();
    {
        let mut states = st.oauth_states.lock();
        insert_oauth_state(&mut states, state_token.clone(), draft, now);
    }

    st.coord.emit_log("INFO", "OAuth", log_msg);
    Ok(Json(json!({
        "url": url,
        "state": state_token,
        "resolved_scope": resolved_scope
    })))
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::api::test_support::build_test_api_state;
    use crate::models::AppConfig;

    #[tokio::test]
    async fn generate_oauth_url_rejects_blank_credentials() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let state = build_test_api_state(tmp.path(), &AppConfig::default());

        let blank_draft = OAuthAppDraft {
            client_id: "   ".into(),
            client_secret: "secret".into(),
            ..Default::default()
        };
        let err = generate_oauth_url(State(state.clone()), Json(blank_draft))
            .await
            .expect_err("blank client_id must return 400");
        assert_eq!(err.0, StatusCode::BAD_REQUEST);

        let missing_secret = OAuthAppDraft {
            client_id: "cid-1".into(),
            client_secret: "  ".into(),
            ..Default::default()
        };
        let err = generate_oauth_url(State(state), Json(missing_secret))
            .await
            .expect_err("blank client_secret must return 400");
        assert_eq!(err.0, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn generate_oauth_url_redirect_uri_fallback_and_reauth_draft_isolation() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let cfg = AppConfig {
            oauth_draft: OAuthAppDraft {
                account_remark: "Saved Global Draft".into(),
                client_id: "global-cid".into(),
                client_secret: "global-sec".into(),
                redirect_uri: "https://draft.example.com/api/oauth/callback".into(),
                scope_mode: "readonly".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let state = build_test_api_state(tmp.path(), &cfg);

        // When both request and server redirect_uri are blank, fall back to cfg.oauth_draft.redirect_uri.
        let reauth_draft = OAuthAppDraft {
            target_account_id: "acc-reauth-1".into(),
            account_remark: "Temp Reauth".into(),
            client_id: "reauth-cid".into(),
            client_secret: "reauth-sec".into(),
            redirect_uri: String::new(),
            scope_mode: "readwrite".into(),
            ..Default::default()
        };
        let Json(body) = generate_oauth_url(State(state.clone()), Json(reauth_draft))
            .await
            .expect("reauth url generation should succeed");
        let parsed = url::Url::parse(body["url"].as_str().unwrap()).unwrap();
        let redirect_q = parsed
            .query_pairs()
            .find(|(k, _)| k == "redirect_uri")
            .map(|(_, v)| v.into_owned());
        assert_eq!(
            redirect_q.as_deref(),
            Some("https://draft.example.com/api/oauth/callback")
        );

        // Reauth must not overwrite persisted global cfg.oauth_draft.
        let persisted = state.coord.db.load_config().unwrap().oauth_draft;
        assert_eq!(persisted.client_id, "global-cid");
        assert!(persisted.target_account_id.is_empty());
    }

    #[tokio::test]
    async fn generate_oauth_url_trims_explicit_redirect_uri_and_records_state() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.server.oauth_redirect_uri = "https://server.example.com/api/oauth/callback".into();
        let state = build_test_api_state(tmp.path(), &cfg);

        let draft = OAuthAppDraft {
            client_id: "cid-trim".into(),
            client_secret: "sec-trim".into(),
            redirect_uri: "  https://custom.example.com/cb  ".into(),
            scope_mode: "readonly".into(),
            ..Default::default()
        };
        let Json(body) = generate_oauth_url(State(state.clone()), Json(draft))
            .await
            .expect("url generation should succeed");
        let state_token = body["state"].as_str().expect("state token");
        let states = state.oauth_states.lock();
        let stored = states.get(state_token).expect("pending state recorded");
        assert_eq!(stored.draft.redirect_uri, "https://custom.example.com/cb");
    }

    #[tokio::test]
    async fn generate_oauth_url_rejects_unsafe_redirect_uri_without_persisting_state() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let state = build_test_api_state(tmp.path(), &AppConfig::default());

        for bad_uri in [
            "javascript:alert(1)",
            "https://user:pass@panel.example.com/cb",
            "https://panel.example.com/cb#fragment",
            "ftp://panel.example.com/cb",
        ] {
            let draft = OAuthAppDraft {
                client_id: "cid-1".into(),
                client_secret: "sec-1".into(),
                redirect_uri: bad_uri.into(),
                scope_mode: "readonly".into(),
                ..Default::default()
            };
            let err = generate_oauth_url(State(state.clone()), Json(draft))
                .await
                .expect_err("unsafe redirect_uri must return 400");
            assert_eq!(err.0, StatusCode::BAD_REQUEST, "uri={bad_uri}");
        }
        assert!(state.oauth_states.lock().is_empty());
        assert!(state
            .coord
            .db
            .load_config()
            .unwrap()
            .oauth_draft
            .client_id
            .is_empty());
    }
}
