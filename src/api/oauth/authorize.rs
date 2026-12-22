use super::state::insert_oauth_state;
use crate::api::config::resolve_oauth_draft_secrets;
use crate::api::{err_resp, internal_err, ApiResult, ApiState};
use crate::models::OAuthAppDraft;
use axum::{extract::State, http::StatusCode, Json};
use chrono::Utc;
use serde_json::json;
use uuid::Uuid;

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
        crate::gdrive::resolve_oauth_scopes(&draft.scope_mode, &draft.custom_scopes);
    let url = crate::gdrive::build_oauth_authorize_url_with_options(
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
