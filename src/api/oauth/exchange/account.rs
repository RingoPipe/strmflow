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

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn scope_has_drive_write_handles_case_and_fallback_precedence() {
        assert!(scope_has_drive_write(
            "https://www.googleapis.com/auth/userinfo.email HTTPS://WWW.GOOGLEAPIS.COM/AUTH/DRIVE",
            "readonly",
            &[]
        ));
        assert!(!scope_has_drive_write(
            "https://www.googleapis.com/auth/drive.readonly",
            "readwrite",
            &[]
        ));
        assert!(scope_has_drive_write(
            "   ",
            "readonly",
            &["https://www.googleapis.com/auth/drive".to_string()]
        ));
        assert!(!scope_has_drive_write(
            "",
            "readwrite",
            &["https://www.googleapis.com/auth/drive.metadata.readonly".to_string()]
        ));
        assert!(scope_has_drive_write("", "full_admin_all", &[]));
        assert!(!scope_has_drive_write("", "unknown_mode", &[]));
    }

    #[test]
    fn apply_oauth_exchange_to_account_defaults_and_trims_fields() {
        let draft = OAuthAppDraft {
            account_remark: "   ".into(),
            client_id: " cid-trim ".into(),
            client_secret: " sec-trim ".into(),
            scope_mode: "readonly".into(),
            custom_scopes: vec!["https://www.googleapis.com/auth/drive".to_string()],
            ..Default::default()
        };
        let created = apply_oauth_exchange_to_account(None, &draft, "rt-1".into(), "  ".into());
        assert_eq!(created.name, "Google 授权账号");
        assert_eq!(created.client_id, "cid-trim");
        assert_eq!(created.client_secret, "sec-trim");
        assert!(!created.read_only_lock);
        assert!(created
            .oauth_scopes
            .contains("https://www.googleapis.com/auth/drive"));

        // Reauth with blank remark preserves existing account name.
        let mut prev = created;
        prev.name = "Preserved Name".into();
        let reauthed = apply_oauth_exchange_to_account(
            Some(prev),
            &draft,
            "rt-2".into(),
            "https://www.googleapis.com/auth/drive.readonly".into(),
        );
        assert_eq!(reauthed.name, "Preserved Name");
        assert_eq!(reauthed.refresh_token, "rt-2");
        assert!(reauthed.read_only_lock);
    }
}
