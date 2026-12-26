use super::*;

#[test]
fn telegram_and_notify_empty_json_match_defaults() {
    let tg: TelegramChannelConfig =
        serde_json::from_str("{}").expect("empty TelegramChannelConfig should deserialize");
    assert_eq!(tg, TelegramChannelConfig::default());
    assert_eq!(tg.parse_mode, "html");
    assert_eq!(tg.template_preset, "compact");
    assert_eq!(tg.emby_poster_style, "backdrop");
    assert_eq!(tg.emby_aggregate_window_secs, 5);
    assert!(tg.enable_inline_buttons);

    let wc: WeChatChannelConfig =
        serde_json::from_str("{}").expect("empty WeChatChannelConfig should deserialize");
    assert_eq!(wc, WeChatChannelConfig::default());
    assert_eq!(wc.mode, "app");
    assert_eq!(wc.touser, "@all");
    assert_eq!(wc.msg_type, "auto");
    assert_eq!(wc.proxy_url, "https://qyapi.weixin.qq.com");

    let custom: CustomMessageNotifyConfig =
        serde_json::from_str("{}").expect("empty CustomMessageNotifyConfig should deserialize");
    assert_eq!(custom, CustomMessageNotifyConfig::default());
    assert_eq!(custom.method, "POST");
    assert!(custom.body_template.contains("{{title}}"));
}

#[test]
fn targets_emby_webhook_and_moviepilot_defaults_and_skip_false() {
    let rclone: RcloneTarget = serde_json::from_str(
        r#"{"id":"rc-1","name":"Main","enabled":true,"host":"http://127.0.0.1:5572"}"#,
    )
    .expect("partial RcloneTarget should deserialize");
    assert_eq!(rclone.endpoint, "/vfs/refresh");
    assert_eq!(rclone.timeout_seconds, 60);
    assert!(rclone.wait_sync);
    assert!(!rclone.clear_password);
    let rclone_json = serde_json::to_string(&rclone).expect("RcloneTarget should serialize");
    assert!(!rclone_json.contains("clear_password"));

    let alist: AlistTarget = serde_json::from_str(
        r#"{"id":"al-1","name":"AList","enabled":true,"host":"http://127.0.0.1:5244"}"#,
    )
    .expect("partial AlistTarget should deserialize");
    assert_eq!(alist.timeout_seconds, 60);

    let emby: EmbyServerConfig = serde_json::from_str(
        r#"{"id":"em-1","name":"Emby","enabled":true,"host":"http://127.0.0.1:8096"}"#,
    )
    .expect("partial EmbyServerConfig should deserialize");
    assert_eq!(emby.time_delay, 1);
    assert!(emby.refresh_on_strm);
    assert!(emby.refresh_on_metadata);
    assert!(emby.refresh_on_wash);

    let plugin = EmbyWebhookPluginConfig::default();
    assert_eq!(plugin.callback_secret.len(), 32);
    assert!(plugin.push_library_new_to_notify);

    let webhook: OutboundWebhookConfig = serde_json::from_str(
        r#"{"id":"wh-1","name":"Hook","enabled":true,"url":"https://example.com/hook"}"#,
    )
    .expect("partial OutboundWebhookConfig should deserialize");
    assert_eq!(webhook.timeout_seconds, 60);
    assert_eq!(webhook.format, WebhookFormat::NativeJson);
    assert!(webhook.notify_unmatched);
    let webhook_json =
        serde_json::to_string(&webhook).expect("OutboundWebhookConfig should serialize");
    assert!(!webhook_json.contains("clear_secret"));
    assert!(webhook_json.contains("\"format\":\"native_json\""));

    let mp: MoviePilotConfig =
        serde_json::from_str("{}").expect("empty MoviePilotConfig should deserialize");
    assert_eq!(mp, MoviePilotConfig::default());
    assert_eq!(mp.timeout_seconds, 3);
    let mp_json = serde_json::to_string(&mp).expect("MoviePilotConfig should serialize");
    assert!(!mp_json.contains("clear_api_key"));
}

#[test]
fn media_server_type_and_webhook_format_serde_and_display() {
    assert_eq!(MediaServerType::default(), MediaServerType::Emby);
    assert_eq!(MediaServerType::Emby.display_name(), "Emby");
    assert_eq!(MediaServerType::Jellyfin.display_name(), "Jellyfin");

    for (variant, expected_json) in [
        (MediaServerType::Emby, "\"emby\""),
        (MediaServerType::Jellyfin, "\"jellyfin\""),
    ] {
        let json = serde_json::to_string(&variant).expect("MediaServerType should serialize");
        assert_eq!(json, expected_json);
        let parsed: MediaServerType =
            serde_json::from_str(&json).expect("MediaServerType should deserialize");
        assert_eq!(parsed, variant);
    }
    assert!(serde_json::from_str::<MediaServerType>("\"plex\"").is_err());

    assert_eq!(WebhookFormat::default(), WebhookFormat::NativeJson);
    for (variant, expected_json) in [
        (WebhookFormat::NativeJson, "\"native_json\""),
        (WebhookFormat::Clouddrive2Compat, "\"clouddrive2_compat\""),
        (WebhookFormat::CustomTemplate, "\"custom_template\""),
    ] {
        let json = serde_json::to_string(&variant).expect("WebhookFormat should serialize");
        assert_eq!(json, expected_json);
        let parsed: WebhookFormat =
            serde_json::from_str(&json).expect("WebhookFormat should deserialize");
        assert_eq!(parsed, variant);
    }
    assert!(serde_json::from_str::<WebhookFormat>("\"xml\"").is_err());
}

#[test]
fn clear_flags_serialize_when_true_and_emby_plugin_empty_json() {
    let rclone: RcloneTarget = serde_json::from_str(
        r#"{"id":"rc-1","name":"Main","enabled":true,"host":"http://127.0.0.1:5572","clear_password":true}"#,
    )
    .expect("RcloneTarget with clear_password=true should deserialize");
    assert!(rclone.clear_password);
    let rclone_json = serde_json::to_string(&rclone).expect("RcloneTarget should serialize");
    assert!(rclone_json.contains("\"clear_password\":true"));

    let webhook: OutboundWebhookConfig = serde_json::from_str(
        r#"{"id":"wh-1","name":"Hook","enabled":true,"url":"https://example.com","clear_secret":true,"format":"custom_template"}"#,
    )
    .expect("OutboundWebhookConfig with clear_secret=true should deserialize");
    assert!(webhook.clear_secret);
    assert_eq!(webhook.format, WebhookFormat::CustomTemplate);
    let webhook_json =
        serde_json::to_string(&webhook).expect("OutboundWebhookConfig should serialize");
    assert!(webhook_json.contains("\"clear_secret\":true"));

    let mp = MoviePilotConfig {
        clear_api_key: true,
        ..MoviePilotConfig::default()
    };
    let mp_json = serde_json::to_string(&mp).expect("MoviePilotConfig should serialize");
    assert!(mp_json.contains("\"clear_api_key\":true"));

    let plugin_empty: EmbyWebhookPluginConfig =
        serde_json::from_str("{}").expect("empty EmbyWebhookPluginConfig should deserialize");
    assert!(plugin_empty.callback_secret.is_empty());
    assert!(plugin_empty.push_library_new_to_notify);
    assert!(!plugin_empty.sync_delete_enabled);
    assert!(plugin_empty.sync_delete_exclude_dirs.is_empty());
    assert_ne!(
        EmbyWebhookPluginConfig::default().callback_secret,
        EmbyWebhookPluginConfig::default().callback_secret
    );

    let jellyfin: EmbyServerConfig = serde_json::from_str(
        r#"{"id":"jf-1","name":"Jellyfin","server_type":"jellyfin","enabled":true,"host":"http://127.0.0.1:8096","path_mappings":[{"from_prefix":"/a","to_prefix":"/b"}]}"#,
    )
    .expect("Jellyfin EmbyServerConfig should deserialize");
    assert_eq!(jellyfin.server_type, MediaServerType::Jellyfin);
    assert_eq!(jellyfin.path_mappings.len(), 1);
    assert_eq!(jellyfin.path_mappings[0].from_prefix, "/a");
    assert_eq!(jellyfin.path_mappings[0].to_prefix, "/b");
}

#[test]
fn telegram_nested_models_and_notify_partial_overrides() {
    let topic: TelegramTopicRouting =
        serde_json::from_str("{}").expect("empty TelegramTopicRouting should deserialize");
    assert_eq!(topic, TelegramTopicRouting::default());

    let btn: TelegramInlineButtonTemplate =
        serde_json::from_str("{}").expect("empty TelegramInlineButtonTemplate should deserialize");
    assert_eq!(btn, TelegramInlineButtonTemplate::default());

    let saved: TelegramSavedTemplate =
        serde_json::from_str("{}").expect("empty TelegramSavedTemplate should deserialize");
    assert_eq!(saved, TelegramSavedTemplate::default());

    let tg_json = r#"{
        "enabled": true,
        "message_thread_id": 42,
        "saved_templates": [
            {
                "id": "tpl-1",
                "name": "Default",
                "event": "emby_new",
                "inline_buttons": [[{"text": "Open", "url": "https://example.com", "style": "primary"}]]
            }
        ],
        "category_routes": {
            "movies": {"chat_id": "-100123", "message_thread_id": 7, "disable_notification": true}
        }
    }"#;
    let tg: TelegramChannelConfig =
        serde_json::from_str(tg_json).expect("TelegramChannelConfig should deserialize");
    assert!(tg.enabled);
    assert_eq!(tg.message_thread_id, Some(42));
    assert_eq!(tg.saved_templates.len(), 1);
    let buttons = tg.saved_templates[0]
        .inline_buttons
        .as_ref()
        .expect("inline_buttons should be present");
    assert_eq!(buttons[0][0].style, "primary");
    let route = tg
        .category_routes
        .get("movies")
        .expect("movies route should exist");
    assert_eq!(route.chat_id, "-100123");
    assert_eq!(route.message_thread_id, Some(7));
    assert_eq!(route.disable_notification, Some(true));

    let wc: WeChatChannelConfig =
        serde_json::from_str(r#"{"notify_realtime_strm": false, "notify_emby_event": false}"#)
            .expect("partial WeChatChannelConfig should deserialize");
    assert!(!wc.notify_realtime_strm);
    assert!(!wc.notify_emby_event);
    assert!(wc.notify_sync_task);
    assert!(wc.notify_circuit_breaker);
    assert!(wc.notify_system_health);

    let custom: CustomMessageNotifyConfig = serde_json::from_str(
        r#"{"notify_system_health": false, "headers": {"X-Api-Key": "secret"}}"#,
    )
    .expect("partial CustomMessageNotifyConfig should deserialize");
    assert!(!custom.notify_system_health);
    assert!(custom.notify_realtime_strm);
    assert_eq!(
        custom.headers.get("X-Api-Key").map(String::as_str),
        Some("secret")
    );
}

#[test]
fn integration_configs_redact_secrets_and_header_values_in_debug() {
    use std::collections::HashMap;

    let emby = EmbyServerConfig {
        id: "em-1".to_string(),
        name: "Emby".to_string(),
        server_type: MediaServerType::Emby,
        enabled: true,
        host: "http://127.0.0.1:8096".to_string(),
        public_host: String::new(),
        api_key: "emby-secret-key".to_string(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: Vec::new(),
    };
    let plugin = EmbyWebhookPluginConfig {
        callback_secret: "emby-callback-secret".to_string(),
        ..EmbyWebhookPluginConfig::default()
    };
    let mp = MoviePilotConfig {
        api_key: "mp-secret-key".to_string(),
        ..MoviePilotConfig::default()
    };
    let wc = WeChatChannelConfig {
        appsecret: "wechat-app-secret".to_string(),
        bot_webhook_key: "wechat-bot-key".to_string(),
        ..WeChatChannelConfig::default()
    };
    let mut custom_headers = HashMap::new();
    custom_headers.insert("Authorization".to_string(), "Bearer custom-tok".to_string());
    custom_headers.insert("X-Empty".to_string(), String::new());
    let custom = CustomMessageNotifyConfig {
        headers: custom_headers,
        ..CustomMessageNotifyConfig::default()
    };
    let rclone = RcloneTarget {
        id: "rc-1".to_string(),
        name: "Rclone".to_string(),
        enabled: true,
        host: "http://127.0.0.1:5572".to_string(),
        endpoint: "/vfs/refresh".to_string(),
        username: "user".to_string(),
        password: "rclone-secret-pwd".to_string(),
        clear_password: false,
        timeout_seconds: 60,
        wait_sync: true,
        mappings: Vec::new(),
        regex_mappings: Vec::new(),
    };
    let alist = AlistTarget {
        id: "al-1".to_string(),
        name: "AList".to_string(),
        enabled: true,
        host: "http://127.0.0.1:5244".to_string(),
        token: "alist-secret-tok".to_string(),
        timeout_seconds: 60,
        mappings: Vec::new(),
        regex_mappings: Vec::new(),
    };
    let tg = TelegramChannelConfig {
        bot_token: "123456:telegram-secret-bot-token".to_string(),
        tmdb_api_key: "tg-tmdb-secret".to_string(),
        ..TelegramChannelConfig::default()
    };
    let mut wh_headers = HashMap::new();
    wh_headers.insert("X-Webhook-Auth".to_string(), "wh-header-secret".to_string());
    let wh = OutboundWebhookConfig {
        id: "wh-1".to_string(),
        name: "Hook".to_string(),
        enabled: true,
        url: "https://example.com/hook".to_string(),
        timeout_seconds: 60,
        secret: "outbound-webhook-secret".to_string(),
        clear_secret: false,
        format: WebhookFormat::NativeJson,
        notify_unmatched: true,
        expand_folder_delete: false,
        headers: wh_headers,
        custom_body_template: String::new(),
        path_mappings: Vec::new(),
        regex_mappings: Vec::new(),
    };

    let combined =
        format!("{emby:?} {plugin:?} {mp:?} {wc:?} {custom:?} {rclone:?} {alist:?} {tg:?} {wh:?}");
    for secret in [
        "emby-secret-key",
        "emby-callback-secret",
        "mp-secret-key",
        "wechat-app-secret",
        "wechat-bot-key",
        "Bearer custom-tok",
        "rclone-secret-pwd",
        "alist-secret-tok",
        "123456:telegram-secret-bot-token",
        "tg-tmdb-secret",
        "wh-header-secret",
        "outbound-webhook-secret",
    ] {
        assert!(
            !combined.contains(secret),
            "Debug output must not leak secret {secret}"
        );
    }
    assert!(combined.contains("Authorization"));
    assert!(combined.contains("X-Webhook-Auth"));
    assert!(combined.contains("[REDACTED]"));
}
