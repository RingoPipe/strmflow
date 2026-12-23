use super::scopes::resolve_oauth_scopes;
use anyhow::Result;

/// Generates Google OAuth2 online authorization URL.
pub fn build_oauth_authorize_url(
    client_id: &str,
    redirect_uri: &str,
    scope_mode: &str,
    state_token: &str,
) -> Result<String> {
    build_oauth_authorize_url_with_options(
        client_id,
        redirect_uri,
        scope_mode,
        &[],
        "",
        state_token,
    )
}

/// Generates Google OAuth2 authorization URL with optional custom scopes and `login_hint`.
pub fn build_oauth_authorize_url_with_options(
    client_id: &str,
    redirect_uri: &str,
    scope_mode: &str,
    custom_scopes: &[String],
    login_hint: &str,
    state_token: &str,
) -> Result<String> {
    let scope = resolve_oauth_scopes(scope_mode, custom_scopes);
    let mut u = url::Url::parse("https://accounts.google.com/o/oauth2/v2/auth")?;
    {
        let mut qp = u.query_pairs_mut();
        qp.append_pair("client_id", client_id.trim())
            .append_pair("redirect_uri", redirect_uri.trim())
            .append_pair("response_type", "code")
            .append_pair("scope", &scope)
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent")
            .append_pair("state", state_token);
        if !login_hint.trim().is_empty() {
            qp.append_pair("login_hint", login_hint.trim());
        }
    }
    Ok(u.to_string())
}
