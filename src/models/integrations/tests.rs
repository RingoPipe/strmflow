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
