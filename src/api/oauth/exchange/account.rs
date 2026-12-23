use crate::models::{GoogleAccount, GoogleAuthType, OAuthAppDraft};
use chrono::Utc;
use uuid::Uuid;

pub(in super::super) fn scope_has_drive_write(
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

pub(in super::super) fn apply_oauth_exchange_to_account(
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
