#![warn(clippy::too_many_lines)]

mod app;
mod auth;
mod google;
mod server;
mod storage;
mod system;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

pub use app::AppConfig;
pub use auth::{
    constant_time_eq, generate_random_password, hash_password, is_password_hashed, mask_email,
    verify_password, AuthConfig, PASSWORD_HASH_PREFIX,
};
pub use google::{GoogleGlobalConfig, OAuthAppDraft};
pub use server::{normalize_brand_icon, ServerConfig, DEFAULT_BRAND_ICON};
pub use storage::{
    resolve_effective_tmdb_api_key, CloudStatusRule, FileManagerRoot, StrmDefaultsConfig,
};
pub use system::{HealthMonitorConfig, LoggingConfig, UpdateConfig};

#[cfg(test)]
use auth::pbkdf2_hmac_sha256;

pub(super) fn redacted_secret_str(value: &str) -> &'static str {
    if value.trim().is_empty() {
        ""
    } else {
        "[REDACTED]"
    }
}
