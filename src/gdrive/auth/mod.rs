mod oauth;
mod service_account;
mod token;

pub use oauth::{
    build_oauth_authorize_url, build_oauth_authorize_url_with_options, oauth_scope_for_mode,
    resolve_oauth_scopes,
};
pub use service_account::{
    parse_service_account_jsons, sign_service_account_jwt, ParsedServiceAccountJson,
};
pub(in crate::gdrive) use token::{AuthBackoffState, CachedSigningKey, CachedToken};
#[cfg(test)]
pub(in crate::gdrive) use token::{
    DEFAULT_TOKEN_TTL_SECS, MAX_TOKEN_TTL_SECS, TOKEN_EXPIRY_SAFETY_MARGIN_SECS,
};

use super::HubInner;

/// Borrowed authentication sub-client for OAuth2 / Service Account token management.
#[derive(Clone, Copy)]
pub struct GdriveAuthClient<'a> {
    pub(in crate::gdrive) inner: &'a HubInner,
}
