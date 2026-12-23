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
