use crate::integrations::telegram_fmt::TelegramFormatMode;
use crate::models::{CustomMessageNotifyConfig, TelegramChannelConfig, WeChatChannelConfig};
use regex::RegexBuilder;

const FILTER_WORD_REGEX_SIZE_LIMIT_BYTES: usize = 256 * 1024;

pub(crate) fn hit_filter_words(text: &str, filter_words: &str) -> bool {
    for token in filter_words
        .split(['\n', ';', '；'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Ok(re) = RegexBuilder::new(token)
            .size_limit(FILTER_WORD_REGEX_SIZE_LIMIT_BYTES)
            .build()
        {
            if re.is_match(text) {
                return true;
            }
        } else if text.contains(token) {
            return true;
        }
    }
    false
}

#[derive(Clone, Copy)]
struct CategoryToggles {
    enabled: bool,
    realtime_strm: bool,
    sync_task: bool,
    circuit_breaker: bool,
    emby_event: bool,
    system_health: bool,
}

fn should_dispatch_category(category: &str, toggles: CategoryToggles) -> bool {
    if category == "test" {
        return true;
    }
    toggles.enabled
        && match category {
            "realtime_strm" => toggles.realtime_strm,
            "sync_task" => toggles.sync_task,
            "circuit_breaker" => toggles.circuit_breaker,
            "emby_event" => toggles.emby_event,
            "system_health" => toggles.system_health,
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
        CategoryToggles {
            enabled: tg.enabled,
            realtime_strm: tg.notify_realtime_strm,
            sync_task: tg.notify_sync_task,
            circuit_breaker: tg.notify_circuit_breaker,
            emby_event: tg.notify_emby_event,
            system_health: tg.notify_system_health,
        },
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
        CategoryToggles {
            enabled: wc.enabled,
            realtime_strm: wc.notify_realtime_strm,
            sync_task: wc.notify_sync_task,
            circuit_breaker: wc.notify_circuit_breaker,
            emby_event: wc.notify_emby_event,
            system_health: wc.notify_system_health,
        },
    ) && (category == "test" || !hit_filter_words(filter_text, &wc.filter_words))
}

pub(super) fn is_custom_notify_eligible(cm: &CustomMessageNotifyConfig, category: &str) -> bool {
    should_dispatch_category(
        category,
        CategoryToggles {
            enabled: cm.enabled,
            realtime_strm: cm.notify_realtime_strm,
            sync_task: cm.notify_sync_task,
            circuit_breaker: cm.notify_circuit_breaker,
            emby_event: cm.notify_emby_event,
            system_health: cm.notify_system_health,
        },
    ) && !cm.url.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_system_health_routing_respects_channel_toggles() {
        let mut tg = TelegramChannelConfig {
            enabled: true,
            bot_token: "tok".to_string(),
            chat_id: "-1001".to_string(),
            ..TelegramChannelConfig::default()
        };
        assert!(is_telegram_eligible(&tg, "system_health", &["alert"]));
        tg.notify_system_health = false;
        assert!(!is_telegram_eligible(&tg, "system_health", &["alert"]));
        assert!(is_telegram_eligible(&tg, "test", &["alert"]));

        let mut wc = WeChatChannelConfig {
            enabled: true,
            ..WeChatChannelConfig::default()
        };
        assert!(is_wechat_eligible(&wc, "system_health", "alert"));
        wc.notify_system_health = false;
        assert!(!is_wechat_eligible(&wc, "system_health", "alert"));

        let mut cm = CustomMessageNotifyConfig {
            enabled: true,
            url: "https://notify.example.com/hook".to_string(),
            ..CustomMessageNotifyConfig::default()
        };
        assert!(is_custom_notify_eligible(&cm, "system_health"));
        assert!(is_custom_notify_eligible(&cm, "sync_task"));
        cm.notify_system_health = false;
        assert!(!is_custom_notify_eligible(&cm, "system_health"));
        assert!(is_custom_notify_eligible(&cm, "sync_task"));
        assert!(is_custom_notify_eligible(&cm, "test"));
    }

    #[test]
    fn test_hit_filter_words_delimiters_regex_and_invalid_regex_literal_fallback() {
        assert!(!hit_filter_words("hello world", ""));
        assert!(!hit_filter_words("hello world", "  ;\n； "));
        assert!(hit_filter_words("alert: foo_123", "bar;foo_\\d+"));
        assert!(hit_filter_words("中文过滤命中", "未命中；过滤命中"));
        assert!(hit_filter_words("literal [unclosed token", "[unclosed"));
        assert!(!hit_filter_words("other text", "[unclosed"));
    }

    #[test]
    fn test_telegram_eligibility_category_route_override_and_filter_bypass_for_test() {
        let mut tg = TelegramChannelConfig {
            enabled: true,
            bot_token: "bot-tok".to_string(),
            chat_id: "   ".to_string(),
            filter_words: "blocked".to_string(),
            ..TelegramChannelConfig::default()
        };
        assert!(!is_telegram_eligible(&tg, "sync_task", &["ok"]));

        tg.category_routes.insert(
            "sync_task".to_string(),
            crate::models::TelegramTopicRouting {
                chat_id: "-100999".to_string(),
                message_thread_id: None,
                disable_notification: None,
            },
        );
        assert!(is_telegram_eligible(&tg, "sync_task", &["ok"]));
        assert!(!is_telegram_eligible(
            &tg,
            "sync_task",
            &["contains blocked word"]
        ));

        // Blank bot_token always blocks even for test category.
        tg.chat_id = "-1001".to_string();
        assert!(is_telegram_eligible(
            &tg,
            "test",
            &["contains blocked word"]
        ));
        tg.bot_token = "  ".to_string();
        assert!(!is_telegram_eligible(&tg, "test", &["ok"]));
    }
}
