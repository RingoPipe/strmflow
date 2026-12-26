use super::*;

#[test]
fn test_rich_validator_allows_full_telegram_elements_and_warns_softly() {
    let html = r#"<h3>标题</h3>
<table bordered striped compact>
<tr><td>⭐ 评分</td><td><b>8.9</b></td><td>📂 分类</td><td><b>剧集</b></td></tr>
<tr><td>🗂️ 媒体库</td><td colspan="3">动漫番剧</td></tr>
</table>
<details><summary>📝 剧情简介</summary><p>测试内容 <tg-spoiler>剧透</tg-spoiler> <mark>高亮</mark></p></details>
<pre><code class="language-diff">+ S01E01.strm</code></pre>
<tg-button-row><tg-button type="url" url="https://example.com">打开</tg-button></tg-button-row>
<footer><tg-time unix="1765760000" format="dT">2026-12-15 09:00:00</tg-time></footer>"#;
    let (errs, warns) = validate_telegram_rich_html(html, true, true);
    assert!(errs.is_empty(), "unexpected errors: {:?}", errs);
    assert_eq!(warns.len(), 1);
    assert!(warns[0].message.contains("<h3>"));
}

#[test]
fn test_rich_validator_catches_block_in_td_and_unclosed_tag() {
    let html = "<table><tr><td><p>bad</p></td></tr></table>\n<b>unclosed";
    let (errs, _) = validate_telegram_rich_html(html, false, false);
    assert!(errs
        .iter()
        .any(|e| e.message.contains("不允许嵌套块级标签")));
    assert!(errs.iter().any(|e| e.message.contains("未闭合")));
}

#[test]
fn test_rich_validator_blocks_unsafe_href() {
    let html = r#"<p><a href="javascript:alert(1)">click</a></p>"#;
    let (errs, _) = validate_telegram_rich_html(html, false, false);
    assert_eq!(errs.len(), 1);
    assert!(errs[0].message.contains("协议不受支持"));

    let bypass = r#"<p><a data-href="https://ok.com" href = "javascript:alert('{{x}}')">click</a></p><tg-button-row><tg-button type="url" url="javascript:void(0)">btn</tg-button></tg-button-row>"#;
    let (errs2, _) = validate_telegram_rich_html(bypass, true, false);
    assert_eq!(
        errs2.len(),
        2,
        "expected both bypasses blocked: {:?}",
        errs2
    );
}

#[test]
fn test_template_syntax_supports_nested_if_and_else() {
    let ok = "{{#if rating}}{{rating}}{{else}}-{{/if}}{{#if a}}{{#if b}}x{{/if}}{{/if}}";
    assert!(validate_template_syntax(ok, "rich").is_empty());

    let bad = "{{#if rating}}{{else}}{{else}}{{/if}}";
    let errs = validate_template_syntax(bad, "rich");
    assert_eq!(errs.len(), 1);
    assert!(errs[0].message.contains("重复"));
}

#[test]
fn test_standard_validator_flags_rich_only_tags() {
    let (errs, _) = validate_telegram_standard_html(
        "<table><tr><td>A</td></tr></table>",
        true,
        false,
        TELEGRAM_STANDARD_HTML_MAX_CHARS,
    );
    assert!(errs
        .iter()
        .any(|e| e.message.contains("请切换到 Rich Message")));
}

#[test]
fn test_validator_handles_malformed_attrs_and_utf8_template_tokens() {
    let html = r#"<p>{{中文变量}} <a / 中文="1" href="javascript:alert(1)">bad</a></p>"#;
    let (errs, _) = validate_telegram_rich_html(html, true, false);
    assert!(errs.iter().any(|e| e.message.contains("协议不受支持")));

    let unquoted = r#"<p><a href=https://example.com/a/b>ok</a></p>"#;
    let (errs2, _) = validate_telegram_rich_html(unquoted, true, false);
    assert!(errs2.is_empty(), "unexpected errors: {:?}", errs2);
}

#[test]
fn test_validator_empty_and_length_boundaries_with_cjk_and_emoji() {
    let (e_empty, w_empty) = validate_telegram_rich_html("   \n\t  ", false, true);
    assert!(e_empty.is_empty());
    assert!(w_empty.is_empty());

    // Exact boundary with multibyte CJK characters passes without error or warning.
    let exact_std = "番".repeat(TELEGRAM_EMBY_CAPTION_MAX_CHARS);
    let (errs, warns) =
        validate_telegram_standard_html(&exact_std, false, true, TELEGRAM_EMBY_CAPTION_MAX_CHARS);
    assert!(errs.is_empty());
    assert!(warns.is_empty());

    // One character over the standard limit produces a warning with exact line/col.
    let over_std = format!("{}🎬", "番".repeat(TELEGRAM_EMBY_CAPTION_MAX_CHARS));
    let (errs_over, warns_over) =
        validate_telegram_standard_html(&over_std, false, true, TELEGRAM_EMBY_CAPTION_MAX_CHARS);
    assert!(errs_over.is_empty());
    assert_eq!(warns_over.len(), 1);
    assert_eq!(warns_over[0].severity, "warning");
    assert_eq!(warns_over[0].line, 1);
    assert_eq!(warns_over[0].column, TELEGRAM_EMBY_CAPTION_MAX_CHARS + 1);

    // One character over the rich limit produces an error.
    let over_rich = format!("{}\n🎬", "字".repeat(TELEGRAM_RICH_HTML_MAX_CHARS));
    let (rich_errs, _) = validate_telegram_rich_html(&over_rich, false, true);
    assert_eq!(rich_errs.len(), 1);
    assert_eq!(rich_errs[0].severity, "error");
    assert!(rich_errs[0].message.contains("32768"));
}

#[test]
fn test_validator_comments_and_malformed_angle_brackets() {
    // Comments are allowed in Rich HTML but rejected in Standard HTML.
    let (rich_errs, _) = validate_telegram_rich_html("<!-- note --><p>ok</p>", false, false);
    assert!(rich_errs.is_empty());

    let (std_errs, _) = validate_telegram_standard_html(
        "<!-- note --><b>ok</b>",
        false,
        false,
        TELEGRAM_STANDARD_HTML_MAX_CHARS,
    );
    assert_eq!(std_errs.len(), 1);
    assert!(std_errs[0].message.contains("注释"));

    // Unclosed HTML comment fails in both modes.
    let (unclosed_errs, _) = validate_telegram_rich_html("<p>hi</p><!-- dangling", false, false);
    assert!(unclosed_errs.iter().any(|e| e.message.contains("未闭合")));

    // Standalone `<`, empty `<>`, invalid tag name, and unclosed tag `<b`.
    let (malformed, _) = validate_telegram_rich_html("x < 5 <> <123> <b", false, false);
    assert!(malformed.iter().any(|e| e.message.contains("&lt;")));
    assert!(malformed
        .iter()
        .any(|e| e.message.contains("空的 HTML 标签")));
    assert!(malformed.iter().any(|e| e.message.contains("缺少闭合")));
}

#[test]
fn test_validator_void_tags_misnested_and_stray_closers() {
    let (ok_void, _) = validate_telegram_rich_html(
        "<p>a<br>b<br/>c</p><hr/><img src=\"tg://photo?id=p\">",
        false,
        false,
    );
    assert!(ok_void.is_empty(), "unexpected errors: {:?}", ok_void);

    let (bad_void, _) = validate_telegram_rich_html("<p>a</br></p>", false, false);
    assert_eq!(bad_void.len(), 1);
    assert!(bad_void[0].message.contains("不需要闭合标签"));

    let (misnested, _) = validate_telegram_rich_html("<b><i>text</b></i>", false, false);
    assert!(misnested
        .iter()
        .any(|e| e.message.contains("错位的闭合标签")));
    assert!(misnested
        .iter()
        .any(|e| e.message.contains("多余的闭合标签")));

    let (unsupported_close, _) = validate_telegram_rich_html("</script>", false, false);
    assert_eq!(unsupported_close.len(), 1);
    assert!(unsupported_close[0].message.contains("不支持"));
}

#[test]
fn test_validator_standard_span_links_and_rich_warnings() {
    // Standard HTML allows only `class="tg-spoiler"` on <span>.
    let (ok_span, _) = validate_telegram_standard_html(
        r#"<span class="foo tg-spoiler">secret</span>"#,
        false,
        false,
        TELEGRAM_STANDARD_HTML_MAX_CHARS,
    );
    assert!(ok_span.is_empty());

    let (bad_span, _) = validate_telegram_standard_html(
        r#"<span class="badge">4K</span>"#,
        false,
        false,
        TELEGRAM_STANDARD_HTML_MAX_CHARS,
    );
    assert_eq!(bad_span.len(), 1);
    assert!(bad_span[0].message.contains("tg-spoiler"));

    // <a> without href emits a warning; safe schemes pass; single-quoted unsafe scheme fails.
    let (link_errs, link_warns) = validate_telegram_rich_html(
        r#"<p><a>no-href</a> <a href='tg://user?id=1'>tg</a> <a href="mailto:a@b.com">mail</a> <a href="">empty</a> <a href='data:text/html,hi'>bad</a></p><blockquote>quote</blockquote>"#,
        false,
        false,
    );
    assert_eq!(link_errs.len(), 1);
    assert!(link_errs[0].message.contains("data:text/html,hi"));
    assert!(link_warns.iter().any(|w| w.message.contains("缺少 `href`")));
    assert!(link_warns
        .iter()
        .any(|w| w.message.contains("<blockquote>")));
}

#[test]
fn test_template_syntax_edge_cases_and_unicode_positions() {
    let cases = [
        ("prefix {{unclosed", "未闭合"),
        ("{{   }}", "空模板占位符"),
        ("{{#if bad-var}}x{{/if}}", "无效的条件块"),
        ("{{ #if ok}}x{{/if}}", "紧贴"),
        ("{{else}}", "孤立的 `{{else}}`"),
        ("{{/if}}", "多余的闭合条件"),
        ("{{#each items}}x{{/each}}", "不支持的模板指令"),
        ("{{bad-name}}", "非法字符"),
        ("第一行\n中文{{#if ok}}unclosed", "缺少 `{{/if}}`"),
    ];
    for (tpl, expected) in cases {
        let errs = validate_template_syntax(tpl, "rich");
        assert!(
            errs.iter().any(|e| e.message.contains(expected)),
            "template `{tpl}` expected `{expected}`, got {:?}",
            errs
        );
    }

    // Verify 1-based line and character column after multibyte CJK prefix.
    let errs = validate_template_syntax("第一行\n中文{{}}", "standard");
    assert_eq!(errs.len(), 1);
    assert_eq!(errs[0].line, 2);
    assert_eq!(errs[0].column, 3);
    assert_eq!(errs[0].target, "standard");
}
