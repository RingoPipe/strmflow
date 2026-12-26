use super::super::{internal_service_err, ServiceError};
use crate::engine::SyncCoordinator;
use crate::models::*;
use chrono::Utc;
use uuid::Uuid;

pub(in crate::api) struct UpsertAccountInput {
    pub id: Option<String>,
    pub name: String,
    pub auth_type: Option<GoogleAuthType>,
    pub client_id: String,
    pub client_secret: String,
    pub refresh_token: String,
    pub sa_private_key: String,
    pub qps_limit: Option<f64>,
    pub enabled: bool,
    pub read_only_lock: Option<bool>,
}

struct ResolvedAccountCredentials {
    client_id: String,
    client_secret: String,
    refresh_token: String,
    sa_private_key: String,
    sa_project_id: String,
    sa_token_uri: String,
}

fn resolve_account_credentials(
    auth_type: GoogleAuthType,
    input: &UpsertAccountInput,
    existing: Option<&GoogleAccount>,
) -> Result<ResolvedAccountCredentials, ServiceError> {
    let same_type_existing = existing.filter(|e| e.auth_type == auth_type);
    if auth_type == GoogleAuthType::ServiceAccount {
        let sa_private_key = if !input.sa_private_key.trim().is_empty() {
            input.sa_private_key.trim().to_string()
        } else if let Some(ex) = same_type_existing.filter(|e| !e.sa_private_key.trim().is_empty())
        {
            ex.sa_private_key.clone()
        } else {
            return Err(ServiceError::BadRequest(
                "请通过批量导入 SA 或提供私钥".to_string(),
            ));
        };
        return Ok(ResolvedAccountCredentials {
            client_id: same_type_existing
                .map(|e| e.client_id.clone())
                .unwrap_or_default(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key,
            sa_project_id: same_type_existing
                .map(|e| e.sa_project_id.clone())
                .unwrap_or_default(),
            sa_token_uri: same_type_existing
                .map(|e| e.sa_token_uri.clone())
                .unwrap_or_default(),
        });
    }

    let client_id = if !input.client_id.trim().is_empty() {
        input.client_id.trim().to_string()
    } else if let Some(ex) = same_type_existing.filter(|e| !e.client_id.trim().is_empty()) {
        ex.client_id.clone()
    } else {
        return Err(ServiceError::BadRequest("请填写 Client ID".to_string()));
    };
    let client_secret = if !input.client_secret.trim().is_empty() {
        input.client_secret.trim().to_string()
    } else if let Some(ex) = same_type_existing.filter(|e| !e.client_secret.trim().is_empty()) {
        ex.client_secret.clone()
    } else {
        return Err(ServiceError::BadRequest("请填写 Client Secret".to_string()));
    };
    let refresh_token = if !input.refresh_token.trim().is_empty() {
        input.refresh_token.trim().to_string()
    } else if let Some(ex) = same_type_existing.filter(|e| !e.refresh_token.trim().is_empty()) {
        ex.refresh_token.clone()
    } else {
        return Err(ServiceError::BadRequest("请填写 Refresh Token".to_string()));
    };
    Ok(ResolvedAccountCredentials {
        client_id,
        client_secret,
        refresh_token,
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
    })
}

pub(in crate::api) async fn upsert_account_service(
    coord: &SyncCoordinator,
    input: UpsertAccountInput,
) -> Result<GoogleAccount, ServiceError> {
    let existing = if let Some(id) = input
        .id
        .as_ref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        coord
            .db
            .get_account(id)
            .await
            .map_err(internal_service_err)?
    } else {
        None
    };

    let auth_type = input
        .auth_type
        .or_else(|| existing.as_ref().map(|e| e.auth_type))
        .unwrap_or(GoogleAuthType::OAuth);
    let creds = resolve_account_credentials(auth_type, &input, existing.as_ref())?;

    let mut acc = GoogleAccount {
        id: existing
            .as_ref()
            .map(|e| e.id.clone())
            .or_else(|| {
                input
                    .id
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| Uuid::new_v4().to_string()),
        name: input.name.trim().to_string(),
        email: existing
            .as_ref()
            .map(|e| e.email.clone())
            .unwrap_or_default(),
        auth_type,
        client_id: creds.client_id,
        client_secret: creds.client_secret,
        refresh_token: creds.refresh_token,
        sa_private_key: creds.sa_private_key,
        sa_project_id: creds.sa_project_id,
        sa_token_uri: creds.sa_token_uri,
        oauth_scopes: existing
            .as_ref()
            .map(|e| e.oauth_scopes.clone())
            .unwrap_or_default(),
        qps_limit: input.qps_limit.filter(|q| q.is_finite() && *q > 0.0),
        enabled: input.enabled,
        read_only_lock: input
            .read_only_lock
            .or_else(|| existing.as_ref().map(|e| e.read_only_lock))
            .unwrap_or(true),
        created_at: existing
            .as_ref()
            .map(|e| e.created_at)
            .unwrap_or_else(Utc::now),
    };
    coord.gdrive.invalidate_account_cache(&acc.id);
    if !acc.is_service_account() {
        if let Ok(email) = coord.gdrive.auth().fetch_account_email(&acc).await {
            acc.email = email;
        }
    }
    coord
        .db
        .upsert_account(&acc)
        .await
        .map_err(internal_service_err)?;
    coord.emit_log(
        "SUCCESS",
        "Account",
        format!(
            "已保存 Google 凭证 '{}' ({})",
            acc.name,
            mask_email(&acc.email)
        ),
    );
    Ok(acc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_input() -> UpsertAccountInput {
        UpsertAccountInput {
            id: None,
            name: "Test".into(),
            auth_type: None,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: None,
        }
    }

    fn existing_sa() -> GoogleAccount {
        GoogleAccount {
            id: "sa-1".into(),
            name: "SA".into(),
            email: "sa@proj.iam.gserviceaccount.com".into(),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: "sa-cid".into(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: "OLD-PEM".into(),
            sa_project_id: "proj-1".into(),
            sa_token_uri: "https://oauth2.googleapis.com/token".into(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            created_at: Utc::now(),
        }
    }

    fn existing_oauth() -> GoogleAccount {
        GoogleAccount {
            id: "oa-1".into(),
            name: "OAuth".into(),
            email: "user@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "old-cid".into(),
            client_secret: "old-csec".into(),
            refresh_token: "old-rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn resolve_account_credentials_service_account_create_and_update() {
        let missing =
            resolve_account_credentials(GoogleAuthType::ServiceAccount, &empty_input(), None);
        assert!(matches!(missing, Err(ServiceError::BadRequest(_))));

        let ex = existing_sa();
        let kept =
            resolve_account_credentials(GoogleAuthType::ServiceAccount, &empty_input(), Some(&ex))
                .ok()
                .unwrap();
        assert_eq!(kept.sa_private_key, "OLD-PEM");
        assert_eq!(kept.client_id, "sa-cid");
        assert_eq!(kept.sa_project_id, "proj-1");
        assert_eq!(kept.sa_token_uri, "https://oauth2.googleapis.com/token");

        let mut rotated_input = empty_input();
        rotated_input.sa_private_key = "  NEW-PEM  ".into();
        let rotated =
            resolve_account_credentials(GoogleAuthType::ServiceAccount, &rotated_input, Some(&ex))
                .ok()
                .unwrap();
        assert_eq!(rotated.sa_private_key, "NEW-PEM");
        assert!(rotated.client_secret.is_empty());
        assert!(rotated.refresh_token.is_empty());
    }

    #[test]
    fn resolve_account_credentials_oauth_validates_required_fields_and_fallbacks() {
        let mut input = empty_input();
        assert!(matches!(
            resolve_account_credentials(GoogleAuthType::OAuth, &input, None),
            Err(ServiceError::BadRequest(_))
        ));

        input.client_id = " cid ".into();
        assert!(matches!(
            resolve_account_credentials(GoogleAuthType::OAuth, &input, None),
            Err(ServiceError::BadRequest(_))
        ));

        input.client_secret = " csec ".into();
        assert!(matches!(
            resolve_account_credentials(GoogleAuthType::OAuth, &input, None),
            Err(ServiceError::BadRequest(_))
        ));

        input.refresh_token = " rt ".into();
        let created = resolve_account_credentials(GoogleAuthType::OAuth, &input, None)
            .ok()
            .unwrap();
        assert_eq!(created.client_id, "cid");
        assert_eq!(created.client_secret, "csec");
        assert_eq!(created.refresh_token, "rt");

        let ex = existing_oauth();
        let preserved =
            resolve_account_credentials(GoogleAuthType::OAuth, &empty_input(), Some(&ex))
                .ok()
                .unwrap();
        assert_eq!(preserved.client_id, "old-cid");
        assert_eq!(preserved.client_secret, "old-csec");
        assert_eq!(preserved.refresh_token, "old-rt");

        // Switching auth types without providing the new auth type's credentials must fail closed.
        let sa = existing_sa();
        assert!(matches!(
            resolve_account_credentials(GoogleAuthType::OAuth, &empty_input(), Some(&sa)),
            Err(ServiceError::BadRequest(_))
        ));
        assert!(matches!(
            resolve_account_credentials(GoogleAuthType::ServiceAccount, &empty_input(), Some(&ex)),
            Err(ServiceError::BadRequest(_))
        ));

        // Switching auth types with partial/new credentials must not bleed client_id across types.
        let mut sa_to_oauth_partial = empty_input();
        sa_to_oauth_partial.client_secret = "new-csec".into();
        sa_to_oauth_partial.refresh_token = "new-rt".into();
        assert!(matches!(
            resolve_account_credentials(GoogleAuthType::OAuth, &sa_to_oauth_partial, Some(&sa)),
            Err(ServiceError::BadRequest(_))
        ));

        let mut oauth_to_sa = empty_input();
        oauth_to_sa.sa_private_key = "NEW-SA-PEM".into();
        let switched_sa =
            resolve_account_credentials(GoogleAuthType::ServiceAccount, &oauth_to_sa, Some(&ex))
                .ok()
                .unwrap();
        assert_eq!(switched_sa.sa_private_key, "NEW-SA-PEM");
        assert!(switched_sa.client_id.is_empty());
        assert!(switched_sa.sa_project_id.is_empty());
        assert!(switched_sa.sa_token_uri.is_empty());
    }
}
