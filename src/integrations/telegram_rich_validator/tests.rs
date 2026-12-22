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
