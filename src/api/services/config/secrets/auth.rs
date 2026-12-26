use crate::api::config::merge_oauth_draft_secrets;
use crate::models::{is_password_hashed, AppConfig};
use uuid::Uuid;

pub(super) fn prepare_auth_secrets(
    incoming: &mut AppConfig,
    existing: &AppConfig,
    preserve_oauth_draft: bool,
) -> Option<String> {
    incoming.auth.username = incoming.auth.username.trim().to_string();
    let auth_enabled_transition = !existing.auth.enabled && incoming.auth.enabled;
    let username_changed = incoming.auth.username != existing.auth.username;
    let (password_changed, pending_plaintext_password) = if incoming.auth.password.trim().is_empty()
    {
        incoming.auth.password = existing.auth.password.clone();
        (false, None)
    } else if is_password_hashed(&incoming.auth.password)
        && incoming.auth.password == existing.auth.password
    {
        (false, None)
    } else {
        let raw_password = std::mem::take(&mut incoming.auth.password);
        (true, Some(raw_password))
    };

    let should_rotate_token = auth_enabled_transition || username_changed || password_changed;
    if should_rotate_token {
        if incoming.auth.api_token.trim().is_empty()
            || incoming.auth.api_token == existing.auth.api_token
        {
            incoming.auth.api_token = Uuid::new_v4().to_string();
        }
    } else {
        if incoming.auth.api_token.trim().is_empty() {
            incoming.auth.api_token = existing.auth.api_token.clone();
        }
        if incoming.auth.api_token.trim().is_empty() {
            incoming.auth.api_token = Uuid::new_v4().to_string();
        }
    }

    let prev_draft = std::mem::take(&mut incoming.oauth_draft);
    incoming.oauth_draft = if preserve_oauth_draft {
        existing.oauth_draft.clone()
    } else {
        merge_oauth_draft_secrets(prev_draft, &existing.oauth_draft)
    };
    pending_plaintext_password
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::hash_password;

    #[test]
    fn prepare_auth_secrets_rotates_token_on_enable_username_or_password_change() {
        let mut existing = AppConfig::default();
        existing.auth.enabled = false;
        existing.auth.username = "admin".into();
        existing.auth.password = hash_password("old-pass");
        existing.auth.api_token = "tok-old".into();
        existing.oauth_draft.client_id = "existing-cid".into();
        existing.oauth_draft.client_secret = "existing-csec".into();

        let mut unchanged = existing.clone();
        unchanged.auth.password.clear();
        unchanged.auth.api_token.clear();
        let pending = prepare_auth_secrets(&mut unchanged, &existing, true);
        assert!(pending.is_none());
        assert_eq!(unchanged.auth.password, existing.auth.password);
        assert_eq!(unchanged.auth.api_token, "tok-old");
        assert_eq!(unchanged.oauth_draft.client_secret, "existing-csec");

        let mut enable_cfg = existing.clone();
        enable_cfg.auth.enabled = true;
        enable_cfg.auth.password = existing.auth.password.clone();
        enable_cfg.auth.api_token = "tok-old".into();
        let pending = prepare_auth_secrets(&mut enable_cfg, &existing, true);
        assert!(pending.is_none());
        assert_ne!(enable_cfg.auth.api_token, "tok-old");
        assert!(!enable_cfg.auth.api_token.is_empty());

        let mut pw_change = existing.clone();
        pw_change.auth.password = "new-plain".into();
        pw_change.auth.api_token = "tok-explicit".into();
        let pending = prepare_auth_secrets(&mut pw_change, &existing, false);
        assert_eq!(pending.as_deref(), Some("new-plain"));
        assert!(pw_change.auth.password.is_empty());
        assert_eq!(pw_change.auth.api_token, "tok-explicit");

        let mut user_change = existing.clone();
        user_change.auth.username = "  root  ".into();
        user_change.auth.password.clear();
        let pending = prepare_auth_secrets(&mut user_change, &existing, true);
        assert!(pending.is_none());
        assert_eq!(user_change.auth.username, "root");
        assert_ne!(user_change.auth.api_token, "tok-old");
    }
}
