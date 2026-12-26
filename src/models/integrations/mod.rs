#![warn(clippy::too_many_lines)]

mod common;
mod emby;
mod moviepilot;
mod notify;
mod targets;
mod telegram;
mod webhook;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

pub use common::{PathRule, RegexMappingRule};
pub use emby::{EmbyServerConfig, EmbyWebhookPluginConfig, MediaServerType};
pub use moviepilot::MoviePilotConfig;
pub use notify::{CustomMessageNotifyConfig, WeChatChannelConfig};
pub use targets::{AlistTarget, RcloneTarget};
pub use telegram::{
    TelegramChannelConfig, TelegramInlineButtonTemplate, TelegramSavedTemplate,
    TelegramTopicRouting,
};
pub use webhook::{OutboundWebhookConfig, WebhookFormat};
