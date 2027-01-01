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

#[test]
fn test_escaping_and_stripping_unicode_cjk_and_markdown_edge_cases() {
    assert_eq!(
        escape_telegram_html("《葬送的芙莉莲》<S01>&\"1080p\" 🎬"),
        "《葬送的芙莉莲》&lt;S01&gt;&amp;&quot;1080p&quot; 🎬"
    );
    assert_eq!(
        escape_telegram_markdown_v2(r"_*[]()~`>#+-=|{}.!\"),
        r"\_\*\[\]\(\)\~\`\>\#\+\-\=\|\{\}\.\!\\"
    );
    assert_eq!(
        escape_telegram_markdown_v2_code(r"C:\Anime\`ep01`.mkv"),
        r"C:\\Anime\\\`ep01\`.mkv"
    );

    // Trailing backslash, expandable quote, spoiler, and line-start quote markers.
    assert_eq!(
        strip_telegram_markdown_v2("**>*加粗* ||剧透||\n>第二行 \\_转义\\"),
        "加粗 剧透\n第二行 _转义\\"
    );
    assert_eq!(strip_telegram_html(""), "");
    assert_eq!(strip_telegram_markdown_v2(""), "");
}

#[test]
fn test_chunking_unicode_cjk_entities_and_markdown_limits() {
    assert_eq!(split_telegram_html_chunks("   \n ", 100, 100), vec![""]);
    assert_eq!(
        split_telegram_markdown_v2_chunks("  \n ", 100, 100),
        vec![""]
    );

    // Multibyte CJK + emoji + HTML entities near split boundaries never panic or sever entities.
    let cjk_html = format!("<b>{}</b>", "葬送的芙莉莲 &amp; 剧场版 🎬 ".repeat(12));
    let html_chunks = split_telegram_html_chunks(&cjk_html, 80, 100);
    assert!(html_chunks.len() >= 2);
    for (idx, chunk) in html_chunks.iter().enumerate() {
        let cap = if idx == 0 { 80 } else { 100 };
        assert!(
            chunk.chars().count() <= cap,
            "chunk {idx} exceeded {cap} chars: {}",
            chunk.chars().count()
        );
        assert!(
            !chunk.ends_with("&am") && !chunk.ends_with("&amp"),
            "severed entity in chunk: {chunk}"
        );
        let mut stack = Vec::new();
        update_tag_stack_for_segment(chunk, &mut stack);
        assert!(stack.is_empty(), "unbalanced tags in chunk: {chunk}");
    }

    // MarkdownV2 splits on line boundaries respecting distinct first_limit vs next_limit.
    let md_lines = (1..=6)
        .map(|i| format!("第{i}行 \\*测试内容\\* 🎬"))
        .collect::<Vec<_>>()
        .join("\n");
    let md_chunks = split_telegram_markdown_v2_chunks(&md_lines, 30, 45);
    assert!(md_chunks.len() >= 3);
    assert!(md_chunks[0].chars().count() <= 30);
    for chunk in &md_chunks[1..] {
        assert!(chunk.chars().count() <= 45);
    }
}

#[test]
fn test_inline_keyboard_caps_rows_buttons_urls_and_disabled_flag() {
    let mut tg = TelegramChannelConfig {
        enable_inline_buttons: true,
        ..Default::default()
    };
    let stats = SyncExecutionStats {
        task_name: "Aniup".into(),
        mode: "FullTreeSync".into(),
        ..Default::default()
    };

    // 10 rows x 6 buttons should be capped at 8 rows x 4 buttons.
    let oversized_rows: Vec<Vec<TelegramInlineButtonTemplate>> = (0..10)
        .map(|r| {
            (0..6)
                .map(|c| TelegramInlineButtonTemplate {
                    text: format!("R{r}C{c}"),
                    url: format!("https://example.com/{r}/{c}"),
                    style: if c == 0 {
                        "PRIMARY".into()
                    } else {
                        "unknown".into()
                    },
                })
                .collect()
        })
        .collect();
    tg.custom_inline_buttons
        .insert("sync_task".into(), oversized_rows);
    let kb = build_sync_event_inline_keyboard(&tg, "sync_task", &stats, &[]).expect("kb");
    let rows = kb["inline_keyboard"].as_array().expect("rows");
    assert_eq!(rows.len(), 8);
    assert_eq!(rows[0].as_array().unwrap().len(), 4);
    assert_eq!(rows[0][0]["style"], "primary");
    assert!(rows[0][1].get("style").is_none());

    // Unsafe/malformed URLs and blank labels are pruned; tg:// and https:// are accepted.
    let long_url = format!("https://example.com/{}", "a".repeat(2050));
    tg.custom_inline_buttons.insert(
        "circuit_breaker".into(),
        vec![vec![
            TelegramInlineButtonTemplate {
                text: "JS".into(),
                url: "javascript:alert(1)".into(),
                style: "danger".into(),
            },
            TelegramInlineButtonTemplate {
                text: "Space".into(),
                url: "https://example.com/has space".into(),
                style: String::new(),
            },
            TelegramInlineButtonTemplate {
                text: "TooLong".into(),
                url: long_url,
                style: String::new(),
            },
            TelegramInlineButtonTemplate {
                text: "TG".into(),
                url: "tg://resolve?domain=strmflow".into(),
                style: "success".into(),
            },
        ]],
    );
    let filtered = build_generic_event_inline_keyboard(&tg, "circuit_breaker", "告警", "内容")
        .expect("filtered kb");
    let f_rows = filtered["inline_keyboard"].as_array().unwrap();
    assert_eq!(f_rows.len(), 1);
    assert_eq!(f_rows[0].as_array().unwrap().len(), 1);
    assert_eq!(f_rows[0][0]["text"], "TG");

    // Disabled flag suppresses keyboards everywhere.
    tg.enable_inline_buttons = false;
    assert!(build_sync_event_inline_keyboard(&tg, "sync_task", &stats, &[]).is_none());
    assert!(build_generic_event_inline_keyboard(&tg, "circuit_breaker", "告警", "内容").is_none());
}

#[test]
fn test_format_modes_labels_durations_and_test_messages() {
    assert_eq!(
        TelegramFormatMode::from_config("rich-html"),
        TelegramFormatMode::RichHtml
    );
    assert!(TelegramFormatMode::RichHtml.is_rich());
    assert_eq!(
        TelegramFormatMode::from_config("rich_md"),
        TelegramFormatMode::RichMarkdown
    );
    assert!(TelegramFormatMode::RichMarkdown.is_rich());
    assert_eq!(
        TelegramFormatMode::from_config("MD"),
        TelegramFormatMode::MarkdownV2
    );
    assert_eq!(
        TelegramFormatMode::from_config("text"),
        TelegramFormatMode::Plain
    );
    assert_eq!(
        TelegramFormatMode::from_config("unknown"),
        TelegramFormatMode::Html
    );
    assert_eq!(TelegramFormatMode::Plain.display_label(), "纯文本");
    assert_eq!(preset_display_label("detailed"), "完整详情");
    assert_eq!(preset_display_label("minimal"), "极简速报");
    assert_eq!(preset_display_label("emby_card"), "影院画报风");
    assert_eq!(preset_display_label("other"), "精简卡片");

    assert_eq!(format_duration_compact(0), "0ms");
    assert_eq!(format_duration_compact(999), "999ms");
    assert_eq!(format_duration_compact(1_500), "1.5s");
    assert_eq!(format_duration_compact(125_000), "2m5s");

    assert_eq!(
        format_sync_folder_label(r"D:\strm\番剧\第 2 季\ep01.strm"),
        "番剧 / 第 2 季"
    );
    assert_eq!(format_sync_folder_label("ep01.strm"), "根目录");

    let empty_stats = SyncExecutionStats::default();
    assert_eq!(format_compact_stats(&empty_stats), "无文件数量变更");

    for parse_mode in ["rich", "rich_md", "html", "markdown_v2", "plain"] {
        let tg = TelegramChannelConfig {
            parse_mode: parse_mode.into(),
            template_preset: "compact".into(),
            ..Default::default()
        };
        let (mode, body) = render_test_telegram_message(&tg, "测试 <A&B>", "正文 *ok*");
        assert_eq!(mode, TelegramFormatMode::from_config(parse_mode));
        assert!(!body.trim().is_empty());
    }
}

#[test]
fn test_alert_rich_table_and_studio_validation_edge_cases() {
    let tg = TelegramChannelConfig {
        parse_mode: "rich".into(),
        template_preset: "compact".into(),
        ..Default::default()
    };
    let structured_alert =
        "任务：动漫全量\n阈值：待删 120 / 上限 50\n状态：已熔断拦截\n请检查网盘挂载状态";
    let rich_alert =
        render_generic_telegram_rich_html(&tg, "circuit_breaker", "删除熔断", structured_alert);
    assert!(rich_alert.contains("<table bordered striped compact>"));
    assert!(rich_alert.contains("触发任务"));
    assert!(rich_alert.contains("熔断阈值"));
    assert!(rich_alert.contains("<hr/>"));
    assert!(rich_alert.contains("请检查网盘挂载状态"));

    // Less than 2 KV lines falls back to plain paragraph without table.
    let simple_alert =
        render_generic_telegram_rich_html(&tg, "circuit_breaker", "告警", "单行提示");
    assert!(!simple_alert.contains("<table"));
    assert!(simple_alert.contains("<p>单行提示</p>"));

    // Empty templates fall back to defaults and validate cleanly for unknown event names.
    let res_ok = validate_telegram_template_draft("unknown_event", "", "", "");
    assert!(res_ok.valid, "expected valid defaults: {:?}", res_ok);
    assert!(!res_ok.previews.is_empty());

    // Invalid template syntax surfaces errors on both targets.
    let res_bad = validate_telegram_template_draft(
        "emby_event",
        "compact",
        "<b>{{unclosed",
        "<table><tr><td><p>bad</p></td></tr></table>",
    );
    assert!(!res_bad.valid);
    assert!(!res_bad.standard_errors.is_empty());
    assert!(!res_bad.rich_errors.is_empty());

    // Empty standard template transpiles to default rich preset.
    let default_rich = transpile_standard_to_rich_html("emby_event", "   ");
    assert!(default_rich.contains("<table bordered striped compact>"));

    // Preset templates exist for all supported categories and fall back cleanly.
    for category in [
        "realtime_strm",
        "sync_task",
        "emby_event",
        "circuit_breaker",
        "other",
    ] {
        for preset in ["minimal", "compact", "detailed"] {
            assert!(!preset_template_for(preset, category).is_empty());
            assert!(!rich_html_preset_template_for(preset, category).is_empty());
        }
    }
}

#[test]
fn test_chunking_handles_zero_and_tiny_limits_and_long_markdown_v2_lines() {
    // HTML chunker must terminate cleanly even with tiny or zero limits and multibyte UTF-8.
    let tiny_html = split_telegram_html_chunks("<b>你好世界🎬</b>", 0, 0);
    assert!(!tiny_html.is_empty());
    let stripped = tiny_html.join("").replace("<b>", "").replace("</b>", "");
    assert!(stripped.contains("你好世界🎬"));

    // Single long MarkdownV2 line exceeding limit must split on char boundaries without dangling `\`.
    let long_escaped = r"\*你好\*".repeat(10);
    let md_chunks = split_telegram_markdown_v2_chunks(&long_escaped, 7, 9);
    assert!(md_chunks.len() >= 4);
    for (idx, chunk) in md_chunks.iter().enumerate() {
        let cap = if idx == 0 { 7 } else { 9 };
        assert!(
            chunk.chars().count() <= cap,
            "chunk {idx} exceeded cap {cap}: {chunk}"
        );
        let trailing_bs = chunk.chars().rev().take_while(|&c| c == '\\').count();
        assert_eq!(
            trailing_bs % 2,
            0,
            "chunk {idx} severed an escape sequence: {chunk}"
        );
    }
    assert_eq!(md_chunks.join(""), long_escaped);
}

#[test]
fn test_html_chunking_does_not_split_inside_long_opening_tag_or_entity() {
    let long_href = format!("https://example.com/path/{}", "a".repeat(80));
    let html = format!("<a href=\"{}\">电影🎬测试</a> 后续正文", long_href);
    let chunks = split_telegram_html_chunks(&html, 30, 30);
    assert!(!chunks.is_empty());
    for (idx, chunk) in chunks.iter().enumerate() {
        let open_lt = chunk.matches('<').count();
        let close_gt = chunk.matches('>').count();
        assert_eq!(
            open_lt, close_gt,
            "chunk {idx} split inside an HTML tag: {chunk}"
        );
        let (errs, _) =
            crate::integrations::telegram_rich_validator::validate_telegram_standard_html(
                chunk, false, false, 4096,
            );
        assert!(
            errs.is_empty(),
            "chunk {idx} produced invalid Telegram HTML ({errs:?}): {chunk}"
        );
    }

    // MarkdownV2 limit=1 must keep leading escape pair intact instead of emitting bare `\`.
    let single_escape_chunks = split_telegram_markdown_v2_chunks(r"\*你好", 1, 1);
    assert_eq!(single_escape_chunks[0], r"\*");
    assert_eq!(single_escape_chunks.join(""), r"\*你好");
}

#[test]
fn test_downgrade_rich_html_preserves_spoiler_span_with_nested_plain_span() {
    let rich = "<span class=\"tg-spoiler\">前置<span class=\"badge\">标签</span>后置</span>";
    let downgraded = downgrade_rich_html_to_legacy_html(rich);
    assert_eq!(downgraded, "<span class=\"tg-spoiler\">前置标签后置</span>");
}

#[test]
fn test_render_template_str_caps_excessive_expansion_on_utf8_boundary() {
    let huge = "影视🎬".repeat(5_000);
    let tpl = "{{v}}{{v}}{{v}}{{v}}{{v}}";
    let vars = std::collections::HashMap::from([("v", huge)]);
    let raw = std::collections::HashSet::new();
    let out = render_template_str(tpl, &vars, &raw);
    assert_eq!(out.chars().count(), template::MAX_RENDERED_TEMPLATE_CHARS);

    let oversized_draft =
        "a".repeat(crate::integrations::telegram_rich_validator::TELEGRAM_TEMPLATE_MAX_CHARS + 10);
    let res = validate_telegram_template_draft("sync_task", "compact", &oversized_draft, "");
    assert!(!res.valid);
    assert!(res.previews.is_empty());
    assert!(!res.standard_errors.is_empty());
}
