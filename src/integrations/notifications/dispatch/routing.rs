use crate::integrations::telegram_fmt::TelegramFormatMode;
use crate::models::{CustomMessageNotifyConfig, TelegramChannelConfig, WeChatChannelConfig};
use regex::Regex;

pub(crate) fn hit_filter_words(text: &str, filter_words: &str) -> bool {
    for token in filter_words
        .split(['\n', ';', '；'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Ok(re) = Regex::new(token) {
            if re.is_match(text) {
                return true;
            }
        } else if text.contains(token) {
            return true;
        }
    }
    false
}

fn should_dispatch_category(
    category: &str,
    enabled: bool,
    notify_realtime_strm: bool,
    notify_sync_task: bool,
    notify_circuit_breaker: bool,
    notify_emby_event: bool,
) -> bool {
    if category == "test" {
        return true;
    }
    enabled
        && match category {
            "realtime_strm" => notify_realtime_strm,
            "sync_task" => notify_sync_task,
            "circuit_breaker" => notify_circuit_breaker,
            "emby_event" => notify_emby_event,
            _ => true,
        }
}

fn telegram_effective_chat_id<'a>(tg: &'a TelegramChannelConfig, category: &str) -> &'a str {
    tg.category_routes
        .get(category)
        .map(|r| r.chat_id.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| tg.chat_id.trim())
}

pub(in crate::integrations::notifications) fn telegram_format_mode(
    tg: &TelegramChannelConfig,
) -> TelegramFormatMode {
    TelegramFormatMode::from_config(&tg.parse_mode)
}

pub(super) fn is_telegram_eligible(
    tg: &TelegramChannelConfig,
    category: &str,
    filter_texts: &[&str],
) -> bool {
    should_dispatch_category(
        category,
        tg.enabled,
        tg.notify_realtime_strm,
        tg.notify_sync_task,
        tg.notify_circuit_breaker,
        tg.notify_emby_event,
    ) && !tg.bot_token.trim().is_empty()
        && !telegram_effective_chat_id(tg, category).is_empty()
        && (category == "test"
            || filter_texts
                .iter()
                .all(|text| !hit_filter_words(text, &tg.filter_words)))
}

pub(super) fn is_wechat_eligible(
    wc: &WeChatChannelConfig,
    category: &str,
    filter_text: &str,
) -> bool {
    should_dispatch_category(
        category,
        wc.enabled,
        wc.notify_realtime_strm,
        wc.notify_sync_task,
        wc.notify_circuit_breaker,
        wc.notify_emby_event,
    ) && (category == "test" || !hit_filter_words(filter_text, &wc.filter_words))
}

pub(super) fn is_custom_notify_eligible(cm: &CustomMessageNotifyConfig, category: &str) -> bool {
    (category == "test" || cm.enabled) && !cm.url.trim().is_empty()
}
