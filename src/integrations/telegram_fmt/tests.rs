use super::super::notifications::EmbyMediaNotifyCard;
use super::chunking::update_tag_stack_for_segment;
use super::*;
use crate::models::{
    DownstreamChangeEvent, SyncExecutionStats, TelegramChannelConfig, TelegramInlineButtonTemplate,
};
use std::collections::{HashMap, HashSet};

#[test]
fn test_sync_folder_label_keeps_show_parent_for_season_dirs() {
    assert_eq!(
        format_sync_folder_label("/mnt/strm/Aniup/某番剧 (2024)/Season 4/ep01.strm"),
        "某番剧 (2024) / Season 4"
    );
    assert_eq!(
        format_sync_folder_label("/mnt/strm/Movies/千与千寻 (2001)/千与千寻.strm"),
        "千与千寻 (2001)"
    );
}

#[test]
fn test_compact_stats_omits_zero_counts_and_translates_modes() {
    let stats = SyncExecutionStats {
        task_name: "Aniup".into(),
        mode: "RealtimeWebhook".into(),
        duration_ms: 4,
        strm_deleted: 1,
        ..Default::default()
    };
    assert_eq!(friendly_sync_mode_label(&stats.mode), "实时监听");
    assert_eq!(format_compact_stats(&stats), "-1 STRM");
}

#[test]
fn test_render_template_nested_if_else_and_html_escaping() {
    let vars = HashMap::from([
        ("title", "A <B> & \"C\"".to_string()),
        ("rating", String::new()),
        ("library", "动漫".to_string()),
    ]);
    let rendered = render_template_str(
        "<b>{{title}}</b> · {{#if rating}}{{rating}}{{else}}-{{/if}}\n{{#if library}}📂 {{library}}{{/if}}",
        &vars,
        &HashSet::new(),
    );
    assert_eq!(
        rendered,
        "<b>A &lt;B&gt; &amp; &quot;C&quot;</b> · -\n📂 动漫"
    );
}

#[test]
fn test_sync_html_uses_nbsp_badges_and_tg_time() {
    let tg = TelegramChannelConfig::default();
    let stats = SyncExecutionStats {
        task_name: "Aniup".into(),
        mode: "RealtimeWebhook".into(),
        duration_ms: 2,
        strm_created: 1,
        ..Default::default()
    };
    let events = vec![DownstreamChangeEvent {
        action: "create".into(),
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: "/FX战士久留美 (2026)/Season 1/VID_20261115_230152_784.strm".into(),
        local_path: "/mnt/strm/FX战士久留美 (2026)/Season 1/VID_20261115_230152_784.strm".into(),
        file_size: 100,
    }];
    let html = render_sync_telegram_html(&tg, "realtime_strm", &stats, &events);
    assert!(html.contains("<b>⚡ 实时同步 · Aniup</b>"));
    assert!(html.contains("+\u{00A0}<code>VID_20261115_230152_784.strm</code>"));
    assert!(html.contains("<tg-time unix="));
}

#[test]
fn test_rich_html_sync_uses_compact_table_and_unified_diff() {
    let tg = TelegramChannelConfig {
        parse_mode: "rich".into(),
        template_preset: "compact".into(),
        ..Default::default()
    };
    let stats = SyncExecutionStats {
        task_name: "Aniup".into(),
        mode: "FullTreeSync".into(),
        duration_ms: 1800,
        strm_created: 2,
        strm_deleted: 1,
        ..Default::default()
    };
    let events = vec![
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/ShowA/Season 1/ep01.strm".into(),
            local_path: "/mnt/strm/ShowA/Season 1/ep01.strm".into(),
            file_size: 100,
        },
        DownstreamChangeEvent {
            action: "delete".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/ShowB/Season 1/old.strm".into(),
            local_path: "/mnt/strm/ShowB/Season 1/old.strm".into(),
            file_size: 100,
        },
    ];
    let rich_html = render_sync_telegram_rich_html(&tg, "sync_task", &stats, &events);
    assert!(rich_html.contains("<p><b>📦 同步完成 · Aniup</b></p>"));
    assert!(!rich_html.contains("<h3>"));
    assert!(rich_html.contains("<table bordered striped compact>"));
    assert!(!rich_html.contains("colspan=\"3\""));
    assert!(rich_html
        .contains("<tr><td>⚙️\u{00A0}模式</td><td><b>目录树全量</b> · ⏱️ <b>1.8s</b></td></tr>"));
    assert!(rich_html.contains("<details><summary>📁 变更明细（2 目录 · 2 项）</summary>"));
    assert!(rich_html.contains("class=\"language-diff\""));
    assert!(rich_html.contains("📁 ShowA / Season 1"));
    assert!(!rich_html.contains("@@"));
    assert!(rich_html.contains("<footer>"));
}

#[test]
fn test_emby_rich_html_shows_library_and_parsed_media_specs_in_two_column_table() {
    let tg = TelegramChannelConfig {
        parse_mode: "rich".into(),
        template_preset: "compact".into(),
        ..Default::default()
    };
    let card = EmbyMediaNotifyCard {
        media_kind: "episode".into(),
        title: "葬送的芙莉莲".into(),
        episode_label: "S01 E09-E12".into(),
        rating: Some(8.9),
        library_name: "动漫番剧".into(),
        tmdb_id: "209867".into(),
        imdb_id: "tt22248376".into(),
        item_path: "/media/Anime/葬送的芙莉莲 (2023)/Season 1/[NC-Raws] 葬送的芙莉莲 - 09 [Baha][WEB-DL][1080p][HEVC 10bit][AAC].mkv".into(),
        public_link: "https://emby.example.com".into(),
        item_id: "102488".into(),
        ..Default::default()
    };
    let html = render_emby_telegram_rich_html(&tg, &card, true);
    assert!(html.contains("<img src=\"tg://photo?id=poster\""));
    assert!(html.contains("<tr><td>📂\u{00A0}媒体库</td><td><b>动漫番剧</b> · 剧集</td></tr>"));
    assert!(html.contains(
        "<tr><td>💎\u{00A0}质量</td><td><code>WEB-DL 1080p</code> <code>HEVC</code> <code>10bit</code> <code>AAC</code></td></tr>"
    ));
    assert!(html.contains("<tr><td>🏷️\u{00A0}制作组</td><td><b>NC-Raws</b></td></tr>"));
    assert!(html.contains("<tr><td>🔗\u{00A0}TMDB</td><td><code>209867</code></td></tr>"));
    assert!(!html.contains("tt22248376"));
    assert!(!html.contains("colspan=\"3\""));
}

#[test]
fn test_emby_inline_keyboard_uses_two_row_pyramid() {
    let card = EmbyMediaNotifyCard {
        media_kind: "episode".into(),
        title: "葬送的芙莉莲".into(),
        public_link: "https://emby.example.com".into(),
        item_id: "100".into(),
        tmdb_id: "209867".into(),
        imdb_id: "tt22248376".into(),
        ..Default::default()
    };
    let kb = build_emby_inline_keyboard(&card).expect("keyboard");
    let rows = kb["inline_keyboard"].as_array().expect("rows");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].as_array().unwrap().len(), 1);
    assert_eq!(rows[0][0]["style"], "primary");
    assert_eq!(rows[1].as_array().unwrap().len(), 2);
}

#[test]
fn test_custom_rich_template_preserves_all_user_elements() {
    let mut tg = TelegramChannelConfig {
        parse_mode: "rich".into(),
        ..Default::default()
    };
    tg.custom_rich_templates.insert(
        "circuit_breaker".into(),
        "<h2>{{title}}</h2><blockquote>{{content}}</blockquote><tg-spoiler>secret</tg-spoiler>"
            .into(),
    );
    let out = render_generic_telegram_rich_html(&tg, "circuit_breaker", "告警", "详情");
    assert!(out.contains("<h2>告警</h2>"));
    assert!(out.contains("<blockquote>详情</blockquote>"));
    assert!(out.contains("<tg-spoiler>secret</tg-spoiler>"));
}

#[test]
fn test_downgrade_rich_html_to_legacy_html_preserves_content() {
    let rich = "<p><b>📦 同步完成 · Aniup</b></p>\n<table bordered striped compact><tr><td>⚙️ 模式</td><td><b>全量同步</b></td><td>⏱️ 耗时</td><td><b>1.8s</b></td></tr></table>\n<details><summary>📁 明细</summary><pre><code class=\"language-diff\">+ S01E01.strm</code></pre></details>\n<footer>🕒 2026-12-15</footer>";
    let legacy = downgrade_rich_html_to_legacy_html(rich);
    assert!(legacy.contains("<b>📦 同步完成 · Aniup</b>"));
    assert!(legacy.contains("⚙️ 模式：<b>全量同步</b> · ⏱️ 耗时：<b>1.8s</b>"));
    assert!(legacy.contains("<b>📁 明细</b>"));
    assert!(legacy.contains("<pre><code class=\"language-diff\">+ S01E01.strm</code></pre>"));
    assert!(!legacy.contains("<table"));
    assert!(!legacy.contains("<details"));
}

#[test]
fn test_transpile_standard_to_rich_html_generates_valid_rich() {
    let std_tpl = preset_template_for("compact", "sync_task");
    let rich = transpile_standard_to_rich_html("sync_task", std_tpl);
    assert!(rich.contains("<table bordered striped compact>"));
    assert!(rich.contains("{{changes_diff_html}}"));
    assert!(rich.contains("<footer>"));
    let res = validate_telegram_template_draft("sync_task", "compact", std_tpl, &rich);
    assert!(
        res.valid,
        "transpiled rich must be valid: {:?}",
        res.rich_errors
    );
}

#[test]
fn test_split_telegram_html_chunks_balances_open_tags_and_details() {
    let body = format!(
        "<details><summary>明细</summary><p>{}</p></details>",
        "第一行内容测试\n".repeat(40)
    );
    let chunks = split_telegram_html_chunks(&body, 160, 200);
    assert!(chunks.len() >= 2);
    assert!(chunks[0].ends_with("</p></details>"));
    assert!(chunks[1].starts_with("<details><summary>续</summary><p>"));
    for chunk in &chunks {
        assert!(chunk.chars().count() <= 200);
    }
}

#[test]
fn test_custom_inline_buttons_interpolation_pruning_and_styles() {
    let card = EmbyMediaNotifyCard {
        title: "葬送的芙莉莲".into(),
        media_kind: "episode".into(),
        tmdb_id: "209867".into(),
        public_link: "https://emby.example.com".into(),
        item_id: "100".into(),
        ..Default::default()
    };

    let mut tg = TelegramChannelConfig::default();
    tg.custom_inline_buttons.insert(
        "emby_event".into(),
        vec![
            vec![TelegramInlineButtonTemplate {
                text: "▶️ 立即看 {{title}}".into(),
                url: "{{emby_url}}".into(),
                style: "success".into(),
            }],
            vec![
                TelegramInlineButtonTemplate {
                    text: "🎬 TMDB".into(),
                    url: "{{tmdb_url}}".into(),
                    style: "".into(),
                },
                TelegramInlineButtonTemplate {
                    text: "🎞️ IMDb".into(),
                    url: "{{imdb_url}}".into(),
                    style: "danger".into(),
                },
            ],
        ],
    );
    let kb = build_emby_event_inline_keyboard(&tg, &card).expect("custom keyboard");
    let rows = kb["inline_keyboard"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][0]["text"], "▶️ 立即看 葬送的芙莉莲");
    assert_eq!(rows[0][0]["style"], "success");
    assert_eq!(rows[1].as_array().unwrap().len(), 1);
    assert_eq!(rows[1][0]["text"], "🎬 TMDB");
    assert!(rows[1][0].get("style").is_none());

    tg.custom_inline_buttons.insert("emby_event".into(), vec![]);
    assert!(build_emby_event_inline_keyboard(&tg, &card).is_none());
}

#[test]
fn test_downgrade_rich_html_strips_non_spoiler_span_pairs_cleanly() {
    let html = r#"<p><span class="badge">4K</span> <span class="tg-spoiler">剧透</span></p>"#;
    let legacy = downgrade_rich_html_to_legacy_html(html);
    assert!(legacy.contains("4K"));
    assert!(legacy.contains(r#"<span class="tg-spoiler">剧透</span>"#));
    assert_eq!(legacy.matches("</span>").count(), 1);
}

#[test]
fn test_generic_renderers_guard_structured_categories_and_preserve_circuit_breaker() {
    let mut tg = TelegramChannelConfig {
        parse_mode: "rich".into(),
        template_preset: "detailed".into(),
        enable_inline_buttons: true,
        ..Default::default()
    };
    for structured in ["sync_task", "realtime_strm", "emby_event"] {
        tg.custom_templates
            .insert(structured.into(), "<b>STRUCTURED {{task_name}}</b>".into());
        tg.custom_rich_templates.insert(
            structured.into(),
            "<p><b>RICH STRUCTURED {{task_name}}</b></p>".into(),
        );
        tg.custom_inline_buttons.insert(
            structured.into(),
            vec![vec![TelegramInlineButtonTemplate {
                text: "Open".into(),
                url: "https://example.com".into(),
                style: "primary".into(),
            }]],
        );

        let html = render_generic_telegram_html(&tg, structured, "Workflow Title", "Body text");
        assert!(html.contains("<b>🔔 Workflow Title</b>"));
        assert!(html.contains("Body text"));
        assert!(!html.contains("STRUCTURED"));

        let rich =
            render_generic_telegram_rich_html(&tg, structured, "Workflow Title", "Body text");
        assert!(rich.contains("<p><b>🔔 Workflow Title</b></p>"));
        assert!(rich.contains("Body text"));
        assert!(!rich.contains("RICH STRUCTURED"));

        let md =
            render_generic_telegram_markdown_v2(&tg, structured, "Workflow Title", "Body text");
        assert!(md.contains("Workflow Title"));
        assert!(md.contains("Body text"));
        assert!(!md.contains("STRUCTURED"));

        assert!(build_generic_event_inline_keyboard(
            &tg,
            structured,
            "Workflow Title",
            "Body text"
        )
        .is_none());
    }

    // Circuit breaker keeps alert preset and custom template/button support.
    let cb_default = render_generic_telegram_html(&tg, "circuit_breaker", "熔断告警", "待删超限");
    assert!(cb_default.contains("<b>🚨 熔断告警</b>"));
    assert!(cb_default.contains("待删超限"));

    tg.custom_templates.insert(
        "circuit_breaker".into(),
        "<b>CB {{title}}</b>: {{content}}".into(),
    );
    tg.custom_inline_buttons.insert(
        "circuit_breaker".into(),
        vec![vec![TelegramInlineButtonTemplate {
            text: "Check {{title}}".into(),
            url: "https://example.com/alerts".into(),
            style: "danger".into(),
        }]],
    );
    let cb_custom = render_generic_telegram_html(&tg, "circuit_breaker", "熔断告警", "待删超限");
    assert_eq!(cb_custom, "<b>CB 熔断告警</b>: 待删超限");
    let cb_kb = build_generic_event_inline_keyboard(&tg, "circuit_breaker", "熔断告警", "待删超限")
        .expect("circuit_breaker custom keyboard");
    assert_eq!(cb_kb["inline_keyboard"][0][0]["text"], "Check 熔断告警");
}

#[test]
fn test_strip_telegram_html_preserves_unclosed_lt_and_single_pass_entities() {
    assert_eq!(
        strip_telegram_html("<b>Title</b> a < b &amp; c"),
        "Title a < b & c"
    );
    assert_eq!(strip_telegram_html("a < b <b>bold</b>"), "a < b bold");
    assert_eq!(strip_telegram_html("&amp;lt;b&amp;gt;"), "&lt;b&gt;");
    assert_eq!(
        strip_telegram_html("&lt;b&gt;literal&lt;/b&gt; &quot;ok&quot;"),
        "<b>literal</b> \"ok\""
    );
}

#[test]
fn test_split_telegram_html_chunks_handles_bare_amp_and_unclosed_lt() {
    let body = format!(
        "<b>A & B</b>\n{}<b>tail</b>",
        "line a < b & c <code>item</code>\n".repeat(10)
    );
    let chunks = split_telegram_html_chunks(&body, 120, 120);
    assert!(chunks.len() >= 2);
    for chunk in &chunks {
        assert!(chunk.chars().count() <= 120);
        let mut stack = Vec::new();
        update_tag_stack_for_segment(chunk, &mut stack);
        assert!(
            stack.is_empty(),
            "unbalanced open tags in chunk: {:?} ({})",
            stack.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            chunk
        );
        assert!(
            !chunk.ends_with("<code") && !chunk.ends_with("</code"),
            "severed HTML tag in chunk: {}",
            chunk
        );
    }
    let joined = chunks.join("");
    assert!(joined.contains("A & B"));
    assert!(joined.contains("a < b & c"));
    assert!(joined.contains("tail"));
}

#[test]
fn test_sync_and_emby_telegram_renderers_use_moviepilot_templates() {
    let mut tg = TelegramChannelConfig::default();
    tg.custom_templates.insert(
        "realtime_strm".into(),
        "Q={{quality}}|G={{release_group}}|S={{media_specs}}".into(),
    );
    tg.custom_templates.insert(
        "emby_event".into(),
        "Q={{quality}}|G={{release_group}}".into(),
    );
    let mp = MpNamingTemplates {
        movie: "{{title}} ({{year}})/{{title}} ({{year}}){% if videoFormat %} - {{videoFormat}}{% endif %}{% if resourceTeam %} [{{resourceTeam}}]{% endif %}{{fileExt}}",
        tv: "{{title}} ({{year}})/Season {{season}}/{{title}} - {{season_episode}}{% if videoFormat %} - {{videoFormat}}{% endif %}{% if resourceTeam %} [{{resourceTeam}}]{% endif %}{{fileExt}}",
    };
    let stats = SyncExecutionStats {
        task_name: "新番连载".into(),
        mode: "RealtimeWebhook".into(),
        strm_created: 1,
        ..Default::default()
    };
    let events = vec![DownstreamChangeEvent {
        action: "create".into(),
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: "/Anime/测试番 (2026)/Season 1/测试番 - S01E01 - 1080p [CustomSubTeam].mkv"
            .into(),
        local_path: "/strm/测试番 (2026)/Season 1/测试番 - S01E01 - 1080p [CustomSubTeam].strm"
            .into(),
        file_size: 1024,
    }];
    let sync_html = render_sync_telegram_html_with_mp(&tg, "realtime_strm", &stats, &events, mp);
    assert!(sync_html.contains("Q=1080p"));
    assert!(sync_html.contains("G=CustomSubTeam"));

    let card = EmbyMediaNotifyCard {
        media_kind: "episode".into(),
        title: "测试番".into(),
        item_path: "/strm/测试番 (2026)/Season 1/测试番 - S01E01 - 2160p [MyFansub].strm".into(),
        ..Default::default()
    };
    let emby_html = render_emby_telegram_html_with_mp(&tg, &card, mp);
    assert!(emby_html.contains("Q=2160p"));
    assert!(emby_html.contains("G=MyFansub"));

    let suppressed_card = EmbyMediaNotifyCard {
        media_kind: "episode".into(),
        title: "测试番".into(),
        item_path: "/strm/测试番 (2026)/Season 1/测试番 - S01E01 - 2160p [MyFansub].strm".into(),
        resolution: "1080p".into(),
        release_group: String::new(),
        suppress_path_spec_fallback: true,
        ..Default::default()
    };
    let suppressed_html = render_emby_telegram_html_with_mp(&tg, &suppressed_card, mp);
    assert!(suppressed_html.contains("Q=1080p"));
    assert!(!suppressed_html.contains("MyFansub"));
}
