use super::{
    AuthConfig, CloudStatusRule, FileManagerRoot, GoogleGlobalConfig, HealthMonitorConfig,
    LoggingConfig, OAuthAppDraft, ServerConfig, StrmDefaultsConfig, UpdateConfig,
};
use crate::models::integrations::{
    AlistTarget, CustomMessageNotifyConfig, EmbyServerConfig, EmbyWebhookPluginConfig,
    MoviePilotConfig, OutboundWebhookConfig, RcloneTarget, RegexMappingRule, TelegramChannelConfig,
    WeChatChannelConfig,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub auth: AuthConfig,
    #[serde(default)]
    pub server: ServerConfig,
    #[serde(default)]
    pub google: GoogleGlobalConfig,
    #[serde(default)]
    pub oauth_draft: OAuthAppDraft,
    #[serde(default)]
    pub logging: LoggingConfig,
    #[serde(default)]
    pub mount_checks: Vec<CloudStatusRule>,
    #[serde(default)]
    pub telegram: TelegramChannelConfig,
    #[serde(default)]
    pub wechat: WeChatChannelConfig,
    #[serde(default)]
    pub custom_notify: CustomMessageNotifyConfig,
    #[serde(default)]
    pub rclone_shared_mappings: Vec<RegexMappingRule>,
    #[serde(default)]
    pub rclone_targets: Vec<RcloneTarget>,
    #[serde(default)]
    pub alist_targets: Vec<AlistTarget>,
    #[serde(default)]
    pub emby_servers: Vec<EmbyServerConfig>,
    #[serde(default)]
    pub emby_webhook: EmbyWebhookPluginConfig,
    #[serde(default)]
    pub moviepilot: MoviePilotConfig,
    #[serde(default)]
    pub outbound_webhooks: Vec<OutboundWebhookConfig>,
    #[serde(default)]
    pub strm_defaults: StrmDefaultsConfig,
    #[serde(default)]
    pub file_manager_roots: Vec<FileManagerRoot>,
    #[serde(default)]
    pub update: UpdateConfig,
    #[serde(default)]
    pub health_monitor: HealthMonitorConfig,
}

impl AppConfig {
    /// Builds an `AppConfig` with the provided `AuthConfig` and default values for
    /// all other fields, avoiding a redundant `AuthConfig::default()` password hash.
    pub fn with_auth(auth: AuthConfig) -> Self {
        Self {
            auth,
            server: ServerConfig::default(),
            google: GoogleGlobalConfig::default(),
            oauth_draft: OAuthAppDraft::default(),
            logging: LoggingConfig::default(),
            mount_checks: Vec::new(),
            telegram: TelegramChannelConfig::default(),
            wechat: WeChatChannelConfig::default(),
            custom_notify: CustomMessageNotifyConfig::default(),
            rclone_shared_mappings: Vec::new(),
            rclone_targets: Vec::new(),
            alist_targets: Vec::new(),
            emby_servers: Vec::new(),
            emby_webhook: EmbyWebhookPluginConfig::default(),
            moviepilot: MoviePilotConfig::default(),
            outbound_webhooks: Vec::new(),
            strm_defaults: StrmDefaultsConfig::default(),
            file_manager_roots: Vec::new(),
            update: UpdateConfig::default(),
            health_monitor: HealthMonitorConfig::default(),
        }
    }
}
