mod debounce;
mod dispatch;
mod validation;

pub(in crate::api) use debounce::handle_gd_webhook_service;
pub(in crate::api) use dispatch::handle_emby_inbound_webhook_service;
#[cfg(test)]
pub(in crate::api) use validation::is_emby_delete_excluded_with_case;
pub(in crate::api) use validation::{
    is_emby_delete_excluded, verify_emby_webhook_secret, GdWebhookInput, WebhookOutcome,
};
