use super::{
    collapse_excess_blank_lines, downgrade_rich_html_to_legacy_html, html_to_telegram_markdown_v2,
    resolve_if_blocks,
};
use std::collections::HashMap;

#[test]
fn resolve_if_blocks_handles_nested_else_and_unclosed_blocks() {
    let mut vars = HashMap::new();
    vars.insert("outer", "yes".to_string());
    vars.insert("inner", "   ".to_string());

    let tpl = "{{#if outer}}A-{{#if inner}}B{{else}}C{{/if}}{{else}}D{{/if}}";
    assert_eq!(resolve_if_blocks(tpl, &vars), "A-C");

    let unclosed = "prefix {{#if outer}}tail";
    assert_eq!(
        resolve_if_blocks(unclosed, &vars),
        "prefix {{#if outer}}tail"
    );
}

#[test]
fn collapse_excess_blank_lines_preserves_pre_block_spacing() {
    let input = "\n\nline1\n\n\nline2\n<pre>\n\n  keep\n\n</pre>\n\n\nline3\n\n";
    let expected = "line1\n\nline2\n<pre>\n\n  keep\n\n</pre>\n\nline3";
    assert_eq!(collapse_excess_blank_lines(input), expected);
}

#[test]
fn html_to_telegram_markdown_v2_converts_tags_code_and_expandable_quote() {
    let html = "<b>Title &amp; Co</b> <code>a`b\\c</code>\n<blockquote expandable><i>note</i></blockquote>";
    let md = html_to_telegram_markdown_v2(html);
    assert!(md.contains("*Title & Co*"));
    assert!(md.contains("`a\\`b\\\\c`"));
    assert!(md.contains("**>_note_||"));
}

#[test]
fn downgrade_rich_html_formats_tables_and_preserves_only_spoiler_spans() {
    let rich = r#"<span class="badge">drop</span><span class="tg-spoiler">secret</span><table><tr><td>Key</td><td>Val</td></tr></table>"#;
    let legacy = downgrade_rich_html_to_legacy_html(rich);
    assert!(legacy.contains("drop"));
    assert!(!legacy.contains(r#"class="badge""#));
    assert!(legacy.contains(r#"<span class="tg-spoiler">secret</span>"#));
    assert!(legacy.contains("Key：Val"));
}

#[test]
fn downgrade_rich_html_handles_empty_comments_lists_headings_and_4col_tables() {
    assert_eq!(downgrade_rich_html_to_legacy_html("   \n "), "");
    let rich = "<!-- ignore --><h2>标题</h2><ul><li>第一项</li><li>第二项</li></ul><mark>重点</mark><hr/><table><tr><th>H1</th><th>H2</th></tr><tr><td>A</td><td>B</td></tr></table>";
    let legacy = downgrade_rich_html_to_legacy_html(rich);
    assert!(!legacy.contains("ignore"));
    assert!(legacy.contains("<b>标题</b>"));
    assert!(legacy.contains("• 第一项"));
    assert!(legacy.contains("<b>重点</b>"));
    assert!(legacy.contains("A · B"));
}

#[test]
fn html_to_telegram_markdown_v2_handles_underline_strike_and_unclosed_quote() {
    let html = "<u>下划线</u> <del>删除线</del>\n<blockquote>未闭合引用 &lt;ok&gt;";
    let md = html_to_telegram_markdown_v2(html);
    assert!(md.contains("__下划线__"));
    assert!(md.contains("~删除线~"));
    assert!(md.contains(">未闭合引用 <ok\\>"));
}

#[test]
fn html_to_telegram_markdown_v2_terminates_on_unclosed_lt_and_deep_if_is_bounded() {
    let md = html_to_telegram_markdown_v2("before <unclosed tag with 中文 and no gt");
    assert!(md.contains("before"));
    assert!(md.contains("<unclosed tag with 中文 and no gt"));

    let mut vars = HashMap::new();
    vars.insert("ok", "1".to_string());
    let depth = 64;
    let mut deep_tpl = String::new();
    for _ in 0..depth {
        deep_tpl.push_str("{{#if ok}}");
    }
    deep_tpl.push_str("leaf");
    for _ in 0..depth {
        deep_tpl.push_str("{{/if}}");
    }
    let rendered = resolve_if_blocks(&deep_tpl, &vars);
    assert!(rendered.contains("leaf"));
}
