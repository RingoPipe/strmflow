use crate::integrations::http::{normalize_base_url, validate_target_url, IntegrationTarget};
use crate::integrations::IntegrationDispatcher;
use crate::models::TelegramChannelConfig;
use anyhow::Result;

pub(crate) const DEFAULT_TELEGRAM_API_BASE: &str = "https://api.telegram.org";

#[derive(Debug, Clone)]
pub(crate) struct ResolvedTelegramTarget {
    pub chat_id: String,
    pub message_thread_id: Option<i64>,
    pub disable_notification: bool,
    pub protect_content: bool,
}

pub(crate) fn resolve_target_for_category(
    tg: &TelegramChannelConfig,
    category: &str,
) -> ResolvedTelegramTarget {
    let default_chat_id = tg.chat_id.trim();
    let route = tg.category_routes.get(category);
    let route_chat_id = route.map(|r| r.chat_id.trim()).filter(|s| !s.is_empty());
    let chat_id = route_chat_id.unwrap_or(default_chat_id).to_string();
    let overrides_chat = route_chat_id.is_some_and(|override_id| override_id != default_chat_id);
    let message_thread_id = if overrides_chat {
        route.and_then(|r| r.message_thread_id)
    } else {
        route
            .and_then(|r| r.message_thread_id)
            .or(tg.message_thread_id)
    };
    let disable_notification = route
        .and_then(|r| r.disable_notification)
        .unwrap_or(tg.disable_notification);
    ResolvedTelegramTarget {
        chat_id,
        message_thread_id,
        disable_notification,
        protect_content: tg.protect_content,
    }
}

pub(crate) fn validate_bot_token(raw: &str) -> Result<&str> {
    let token = raw.trim();
    if token.is_empty() {
        anyhow::bail!("未配置 Telegram Bot Token");
    }
    if token
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '/' | '\\' | '?' | '#'))
    {
        anyhow::bail!("Telegram Bot Token 包含非法字符");
    }
    Ok(token)
}

pub(crate) fn resolve_telegram_api_base(
    dispatcher: &IntegrationDispatcher,
    tg: &TelegramChannelConfig,
) -> Result<String> {
    #[cfg(test)]
    if let Some(base) = dispatcher.telegram_api_base.as_deref() {
        return Ok(normalize_base_url(base).to_string());
    }

    let custom = tg.api_base_url.trim();
    if custom.is_empty() {
        return Ok(DEFAULT_TELEGRAM_API_BASE.to_string());
    }
    let parsed =
        reqwest::Url::parse(custom).map_err(|_| anyhow::anyhow!("Telegram API 地址格式无效"))?;
    if parsed.query().is_some() || parsed.fragment().is_some() {
        anyhow::bail!("Telegram API 基础地址不允许包含查询参数或锚点");
    }
    let normalized = normalize_base_url(custom);
    validate_target_url(dispatcher, IntegrationTarget::Telegram, normalized)?;
    Ok(normalized.to_string())
}
