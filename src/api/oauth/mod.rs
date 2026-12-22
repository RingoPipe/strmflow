#![warn(clippy::too_many_lines)]

mod authorize;
mod callback;
mod exchange;
mod state;

use super::ApiState;
use axum::{
    routing::{get, post},
    Router,
};

pub(super) use callback::maybe_handle_dynamic_oauth_callback;
pub use state::PendingOAuthState;

#[cfg(test)]
use super::config::resolve_oauth_draft_secrets;
#[cfg(test)]
use crate::models::*;
#[cfg(test)]
use callback::{
    escape_html, oauth_callback_html_response, render_oauth_success_html, OAUTH_CALLBACK_CSP,
};
#[cfg(test)]
use exchange::{
    apply_oauth_exchange_to_account, parse_manual_oauth_code_and_state, scope_has_drive_write,
};
#[cfg(test)]
use state::{insert_oauth_state, prune_oauth_states, MAX_OAUTH_STATES, OAUTH_STATE_TTL_SECS};

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route("/oauth/url", post(authorize::generate_oauth_url))
        .route(
            "/oauth/exchange",
            post(exchange::exchange_oauth_code_manual),
        )
}

pub(super) fn public_router() -> Router<ApiState> {
    Router::new()
        .route("/api/oauth/callback", get(callback::handle_oauth_callback))
        .route("/api/oauth/callback/", get(callback::handle_oauth_callback))
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "../tests/oauth.rs"]
mod tests;
