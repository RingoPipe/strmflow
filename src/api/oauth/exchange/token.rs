use super::account::apply_oauth_exchange_to_account;
use crate::api::{bad_request_err, internal_err, ApiState};
use crate::models::{GoogleAccount, OAuthAppDraft};
use axum::{http::StatusCode, Json};

pub(in super::super) enum OAuthExchangeError {
    Client(anyhow::Error),
    Internal(anyhow::Error),
}

impl OAuthExchangeError {
    pub(in super::super) fn message(&self) -> String {
        match self {
            Self::Client(e) | Self::Internal(e) => e.to_string(),
        }
    }

    pub(super) fn into_api_error(self) -> (StatusCode, Json<serde_json::Value>) {
        match self {
            Self::Client(e) => bad_request_err(e),
            Self::Internal(e) => internal_err(e),
        }
    }
}

pub(in super::super) async fn finish_oauth_exchange(
    st: &ApiState,
    draft: &OAuthAppDraft,
    code: &str,
) -> Result<GoogleAccount, OAuthExchangeError> {
    let (_access, refresh, granted_scope) = st
        .coord
        .gdrive
        .auth()
        .exchange_oauth_code(
            draft.client_id.trim(),
            draft.client_secret.trim(),
            draft.redirect_uri.trim(),
            code.trim(),
        )
        .await
        .map_err(OAuthExchangeError::Client)?;

    let target_id = draft.target_account_id.trim();
    let existing = if target_id.is_empty() {
        None
    } else {
        st.coord
            .db
            .get_account(target_id)
            .await
            .map_err(OAuthExchangeError::Internal)?
            .filter(|a| !a.is_service_account())
    };
    let is_reauth = existing.is_some();

    let mut acc = apply_oauth_exchange_to_account(existing, draft, refresh, granted_scope);
    if let Ok(email) = st.coord.gdrive.auth().fetch_account_email(&acc).await {
        let trimmed = email.trim();
        if !trimmed.is_empty() {
            acc.email = trimmed.to_string();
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
mod unit_tests {
    use super::*;

    #[test]
    fn oauth_exchange_error_maps_client_to_400_and_internal_to_500() {
        let client_err = OAuthExchangeError::Client(anyhow::anyhow!("invalid_grant"));
        assert_eq!(client_err.message(), "invalid_grant");
        let (status, Json(body)) = client_err.into_api_error();
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"], "invalid_grant");

        let internal_err = OAuthExchangeError::Internal(anyhow::anyhow!("sqlite busy"));
        assert_eq!(internal_err.message(), "sqlite busy");
        let (status, Json(body)) = internal_err.into_api_error();
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(body.get("error").is_some());
    }
}
