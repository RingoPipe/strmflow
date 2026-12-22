use super::body::split_utf8_by_bytes;
use super::{
    build_wechat_emby_payload, build_wechat_emby_payload_with_mp, build_wechat_sync_payload,
    WeChatPayload,
};
use crate::integrations::notifications::EmbyMediaNotifyCard;
use crate::models::{SyncExecutionStats, WeChatChannelConfig};

#[test]
fn test_wechat_utf8_byte_chunking_never_splits_multibyte_chars() {
    let s = "中文测试行内容\n".repeat(400);
    let chunks = split_utf8_by_bytes(&s, 300);
    assert!(chunks.len() > 2);
    for c in chunks {
        assert!(c.len() <= 300);
    }
}

#[test]
fn test_wechat_auto_mode_builds_emby_news_and_sync_markdown() {
    let wc = WeChatChannelConfig::default();
    let card = EmbyMediaNotifyCard {
        media_kind: "episode".into(),
        title: "葬送的芙莉莲".into(),
        episode_label: "S01 E09".into(),
        rating: Some(8.9),
        library_name: "动漫番剧".into(),
        public_link: "https://emby.example.com".into(),
        item_id: "100".into(),
        ..Default::default()
    };
    let emby_p = build_wechat_emby_payload(&wc, &card, "plain");
    assert!(matches!(emby_p, WeChatPayload::News { .. }));

    let stats = SyncExecutionStats {
        task_name: "Aniup".into(),
        mode: "RealtimeWebhook".into(),
        duration_ms: 8,
        strm_created: 1,
        ..Default::default()
    };
    let sync_p = build_wechat_sync_payload(&wc, "realtime_strm", &stats, &[], "plain");
    assert!(matches!(sync_p, WeChatPayload::Markdown(_)));
}

#[test]
fn test_wechat_emby_payload_uses_moviepilot_template_for_release_group() {
    let wc = WeChatChannelConfig::default();
    let mp = crate::models::MoviePilotConfig {
        tv_rename_format: "{{title}} ({{year}})/Season {{season}}/{{title}} - {{season_episode}}{% if videoFormat %} - {{videoFormat}}{% endif %}{% if resourceTeam %} [{{resourceTeam}}]{% endif %}{{fileExt}}".into(),
        ..Default::default()
    };
    let card = EmbyMediaNotifyCard {
        media_kind: "episode".into(),
        title: "葬送的芙莉莲".into(),
        episode_label: "S01 E09".into(),
        public_link: "https://emby.example.com".into(),
        item_path:
            "/strm/葬送的芙莉莲 (2023)/Season 1/葬送的芙莉莲 - S01E09 - 1080p [CustomTeam].strm"
                .into(),
        ..Default::default()
    };
    let payload = build_wechat_emby_payload_with_mp(&wc, &card, "plain", Some(&mp));
    match payload {
        WeChatPayload::News { description, .. } => {
            assert!(description.contains("1080p"));
            assert!(description.contains("CustomTeam"));
        }
        _ => panic!("expected News payload"),
    }
}

#[test]
fn test_wechat_emby_payload_honors_suppress_path_spec_fallback() {
    let card = EmbyMediaNotifyCard {
        media_kind: "episode".into(),
        title: "葬送的芙莉莲".into(),
        episode_label: "S01 E01-E02".into(),
        public_link: "https://emby.example.com".into(),
        resolution: "1080p".into(),
        media_source: "WEB-DL".into(),
        release_group: String::new(),
        suppress_path_spec_fallback: true,
        item_path:
            "/strm/葬送的芙莉莲 (2023)/Season 1/葬送的芙莉莲 S01E01 2160p.BDRip.LoliHouse.strm"
                .into(),
        ..Default::default()
    };

    let wc_news = WeChatChannelConfig {
        msg_type: "news".into(),
        ..Default::default()
    };
    match build_wechat_emby_payload(&wc_news, &card, "plain") {
        WeChatPayload::News { description, .. } => {
            assert!(description.contains("1080p"));
            assert!(!description.contains("LoliHouse"));
            assert!(!description.contains("2160p"));
        }
        _ => panic!("expected News payload"),
    }

    let wc_md = WeChatChannelConfig {
        msg_type: "markdown".into(),
        ..Default::default()
    };
    match build_wechat_emby_payload(&wc_md, &card, "plain") {
        WeChatPayload::Markdown(md) => {
            assert!(md.contains("1080p"));
            assert!(!md.contains("LoliHouse"));
            assert!(!md.contains("2160p"));
        }
        _ => panic!("expected Markdown payload"),
    }
}
