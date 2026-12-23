use crate::integrations::telegram_client::{
    send_telegram_rich_document, TelegramRichDocumentPayload,
};
use crate::integrations::IntegrationDispatcher;
use crate::models::TelegramChannelConfig;
use reqwest::Client;
use std::fmt::Display;

pub(super) enum RichDeliveryOutcome {
    Sent(String),
    Fatal(String),
    Fallback,
}

pub(super) fn select_telegram_client<'a>(
    dispatcher: &'a IntegrationDispatcher,
    proxy_client: &'a Client,
    tg: &TelegramChannelConfig,
) -> &'a Client {
    if tg.use_google_proxy {
        proxy_client
    } else {
        &dispatcher.lan_client
    }
}

pub(super) fn format_telegram_error(err: impl Display) -> String {
    format!("Telegram 发送失败: {}", err)
}

pub(super) fn has_custom_rich_template(tg: &TelegramChannelConfig, category: &str) -> bool {
    tg.custom_rich_templates
        .get(category)
        .is_some_and(|s| !s.trim().is_empty())
}

pub(super) async fn try_send_rich_document(
    dispatcher: &IntegrationDispatcher,
    cli: &Client,
    tg: &TelegramChannelConfig,
    category: &str,
    doc: &TelegramRichDocumentPayload<'_>,
    fallback_warn_msg: &'static str,
) -> RichDeliveryOutcome {
    match send_telegram_rich_document(dispatcher, cli, tg, category, doc).await {
        Ok(m) => RichDeliveryOutcome::Sent(m),
        Err(err) if !err.allows_format_fallback() => {
            RichDeliveryOutcome::Fatal(format_telegram_error(err.into_anyhow()))
        }
        Err(err) => {
            tracing::warn!(error = %err.into_anyhow(), "{}", fallback_warn_msg);
            RichDeliveryOutcome::Fallback
        }
    }
}
