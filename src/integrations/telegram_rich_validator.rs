use serde::{Deserialize, Serialize};

pub const TELEGRAM_RICH_HTML_MAX_CHARS: usize = 32_768;
pub const TELEGRAM_STANDARD_HTML_MAX_CHARS: usize = 4_096;
pub const TELEGRAM_EMBY_CAPTION_MAX_CHARS: usize = 1_024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TemplateDiagnostic {
    pub line: usize,
    pub column: usize,
    pub severity: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
}

impl TemplateDiagnostic {
    pub fn error(line: usize, column: usize, message: impl Into<String>, target: &str) -> Self {
        Self {
            line: line.max(1),
            column: column.max(1),
            severity: "error".to_string(),
            message: message.into(),
            target: target.to_string(),
        }
    }

    pub fn warning(line: usize, column: usize, message: impl Into<String>, target: &str) -> Self {
        Self {
            line: line.max(1),
            column: column.max(1),
            severity: "warning".to_string(),
            message: message.into(),
            target: target.to_string(),
        }
    }
}

fn is_rich_allowed_tag(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "b"
            | "strong"
            | "i"
            | "em"
            | "u"
            | "ins"
            | "s"
            | "strike"
            | "del"
            | "code"
            | "pre"
            | "a"
            | "br"
            | "hr"
            | "img"
            | "table"
            | "thead"
            | "tbody"
            | "tfoot"
            | "tr"
            | "th"
            | "td"
            | "caption"
            | "details"
            | "summary"
            | "blockquote"
            | "ul"
            | "ol"
            | "li"
            | "dl"
            | "dt"
            | "dd"
            | "mark"
            | "footer"
            | "span"
            | "div"
            | "small"
            | "sub"
            | "sup"
            | "kbd"
            | "input"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "tg-time"
            | "tg-spoiler"
            | "tg-emoji"
            | "tg-button-row"
            | "tg-button"
    )
}

fn is_standard_allowed_tag(tag: &str) -> bool {
    matches!(
        tag,
        "b" | "strong"
            | "i"
            | "em"
            | "u"
            | "ins"
            | "s"
            | "strike"
            | "del"
            | "span"
            | "tg-spoiler"
            | "a"
            | "tg-emoji"
            | "tg-time"
            | "code"
            | "pre"
            | "blockquote"
    )
}

fn is_void_tag(tag: &str) -> bool {
    matches!(tag, "br" | "hr" | "img" | "input")
}

fn is_rich_block_tag(tag: &str) -> bool {
    matches!(
        tag,
        "table"
            | "p"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "blockquote"
            | "pre"
            | "ul"
            | "ol"
            | "dl"
            | "details"
            | "hr"
            | "footer"
            | "tg-button-row"
    )
}

fn is_heading_tag(tag: &str) -> bool {
    matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

fn offset_to_line_col(src: &str, byte_offset: usize) -> (usize, usize) {
    let clamped = byte_offset.min(src.len());
    let mut line = 1usize;
    let mut col = 1usize;
    for (idx, ch) in src.char_indices() {
        if idx >= clamped {
            break;
        }
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

/// Replaces `{{#if ...}}`, `{{else}}`, `{{/if}}`, and `{{var}}` tokens with same-length spaces
/// (preserving newlines) so HTML validation reports exact 1-based line and column offsets.
fn strip_template_tokens_preserving_positions(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let bytes = src.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'{' && bytes[i + 1] == b'{' {
            if let Some(rel_end) = src[i + 2..].find("}}") {
                let end = i + 2 + rel_end + 2;
                for ch in src[i..end].chars() {
                    if ch == '\n' {
                        out.push('\n');
                    } else {
                        for _ in 0..ch.len_utf8() {
                            out.push(' ');
                        }
                    }
                }
                i = end;
                continue;
            }
        }
        if let Some(ch) = src[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

/// Audits StrmFlow template control tokens (`{{#if var}}`, `{{else}}`, `{{/if}}`, `{{var}}`).
pub fn validate_template_syntax(src: &str, target: &str) -> Vec<TemplateDiagnostic> {
    let mut errors: Vec<TemplateDiagnostic> = Vec::new();
    let mut if_stack: Vec<(usize, usize, bool)> = Vec::new();
    let bytes = src.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'{' && bytes[i + 1] == b'{' {
            let (line, col) = offset_to_line_col(src, i);
            let Some(rel_end) = src[i + 2..].find("}}") else {
                errors.push(TemplateDiagnostic::error(
                    line,
                    col,
                    "模板表达式未闭合，缺少 `}}`",
                    target,
                ));
                break;
            };
            let raw_inner = &src[i + 2..i + 2 + rel_end];
            let inner = raw_inner.trim();
            if inner.is_empty() {
                errors.push(TemplateDiagnostic::error(
                    line,
                    col,
                    "空模板占位符 `{{}}`，请填写变量名",
                    target,
                ));
            } else if let Some(rest) = raw_inner.strip_prefix("#if ") {
                let var = rest.trim();
                if var.is_empty() || !var.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    errors.push(TemplateDiagnostic::error(
                        line,
                        col,
                        format!(
                            "无效的条件块 `{{{{{}}}}}`，期望 `{{{{#if 变量名}}}}`",
                            inner
                        ),
                        target,
                    ));
                } else {
                    if_stack.push((line, col, false));
                }
            } else if inner.starts_with("#if") {
                errors.push(TemplateDiagnostic::error(
                    line,
                    col,
                    "条件块语法需紧贴 `{{#if 变量名}}`（`#if` 后须有空格且不要在 `{{` 后留空格）",
                    target,
                ));
            } else if inner == "else" {
                match if_stack.last_mut() {
                    Some((_, _, has_else)) if !*has_else => {
                        *has_else = true;
                    }
                    Some(_) => {
                        errors.push(TemplateDiagnostic::error(
                            line,
                            col,
                            "同一个 `{{#if}}` 条件块内出现重复的 `{{else}}`",
                            target,
                        ));
                    }
                    None => {
                        errors.push(TemplateDiagnostic::error(
                            line,
                            col,
                            "孤立的 `{{else}}`，前面没有对应的 `{{#if ...}}`",
                            target,
                        ));
                    }
                }
            } else if inner == "/if" {
                if if_stack.pop().is_none() {
                    errors.push(TemplateDiagnostic::error(
                        line,
                        col,
                        "多余的闭合条件 `{{/if}}`，前面没有对应的 `{{#if ...}}`",
                        target,
                    ));
                }
            } else if inner.starts_with('#') || inner.starts_with('/') {
                errors.push(TemplateDiagnostic::error(
                    line,
                    col,
                    format!(
                        "不支持的模板指令 `{{{{{}}}}}`，仅支持 `#if` / `else` / `/if`",
                        inner
                    ),
                    target,
                ));
            } else if !inner.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                errors.push(TemplateDiagnostic::error(
                    line,
                    col,
                    format!(
                        "变量名 `{{{{{}}}}}` 包含非法字符，仅允许字母、数字与下划线",
                        inner
                    ),
                    target,
                ));
            }
            i = i + 2 + rel_end + 2;
            continue;
        }
        i += 1;
    }

    for (line, col, _) in if_stack {
        errors.push(TemplateDiagnostic::error(
            line,
            col,
            "条件块 `{{#if ...}}` 未闭合，缺少 `{{/if}}`",
            target,
        ));
    }
    errors
}

fn extract_attr_value(attrs: &str, name: &str) -> Option<String> {
    let bytes = attrs.as_bytes();
    let target = name.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len()
            && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b'_')
        {
            i += 1;
        }
        if i == name_start {
            if i < bytes.len() {
                i += 1;
            }
            continue;
        }
        let attr_name = &bytes[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let value = if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
            let quote = bytes[i];
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            let val = attrs[val_start..i].to_string();
            if i < bytes.len() {
                i += 1;
            }
            val
        } else {
            let val_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                i += 1;
            }
            attrs[val_start..i].to_string()
        };
        if attr_name.eq_ignore_ascii_case(target) {
            return Some(value);
        }
    }
    None
}

fn is_safe_href(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.starts_with("{{") {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("tg://")
        || lower.starts_with("mailto:")
}

#[derive(Debug, Clone)]
struct OpenTagEntry {
    tag: String,
    line: usize,
    is_allowed: bool,
}

fn validate_html_impl(
    src: &str,
    rich_mode: bool,
    target: &str,
    is_template_draft: bool,
    check_max_len: bool,
    max_len_limit: usize,
) -> (Vec<TemplateDiagnostic>, Vec<TemplateDiagnostic>) {
    let mut errors: Vec<TemplateDiagnostic> = Vec::new();
    let mut warnings: Vec<TemplateDiagnostic> = Vec::new();
    if src.trim().is_empty() {
        return (errors, warnings);
    }

    let scan_src = if is_template_draft {
        strip_template_tokens_preserving_positions(src)
    } else {
        src.to_string()
    };

    let bytes = scan_src.as_bytes();
    let mut stack: Vec<OpenTagEntry> = Vec::new();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let (start_line, start_col) = offset_to_line_col(&scan_src, i);

        if scan_src[i..].starts_with("<!--") {
            if let Some(end_rel) = scan_src[i + 4..].find("-->") {
                if !rich_mode {
                    errors.push(TemplateDiagnostic::error(
                        start_line,
                        start_col,
                        "Telegram 普通 HTML 不支持 `<!-- ... -->` 注释，请删除注释",
                        target,
                    ));
                }
                i = i + 4 + end_rel + 3;
                continue;
            }
            errors.push(TemplateDiagnostic::error(
                start_line,
                start_col,
                "HTML 注释未闭合，缺少 `-->`",
                target,
            ));
            break;
        }

        // Scan to closing `>`, respecting quoted attribute values.
        let mut j = i + 1;
        let mut quote: Option<u8> = None;
        let mut found_end = false;
        while j < bytes.len() {
            let b = bytes[j];
            if let Some(q) = quote {
                if b == q {
                    quote = None;
                }
            } else if b == b'"' || b == b'\'' {
                quote = Some(b);
            } else if b == b'>' {
                found_end = true;
                break;
            } else if b == b'<' {
                break;
            }
            j += 1;
        }

        if !found_end {
            // Standalone `<` (e.g. comparison `x < 5` inside prose)
            let next_ch = scan_src[i + 1..].chars().next();
            if next_ch.is_some_and(|c| c.is_ascii_alphabetic() || c == '/') {
                errors.push(TemplateDiagnostic::error(
                    start_line,
                    start_col,
                    "HTML 标签缺少闭合 `>`",
                    target,
                ));
            } else {
                errors.push(TemplateDiagnostic::error(
                    start_line,
                    start_col,
                    "正文中存在未转义的 `<`，在 Telegram HTML 中应写为 `&lt;`",
                    target,
                ));
            }
            i += 1;
            continue;
        }

        let raw_inner = scan_src[i + 1..j].trim();
        let orig_inner = src.get(i + 1..j).map(str::trim).unwrap_or(raw_inner);
        i = j + 1;

        if raw_inner.is_empty() {
            errors.push(TemplateDiagnostic::error(
                start_line,
                start_col,
                "空的 HTML 标签 `<>`",
                target,
            ));
            continue;
        }

        let is_closing = raw_inner.starts_with('/');
        let self_closing = !is_closing && raw_inner.ends_with('/');
        let body = if is_closing {
            raw_inner[1..].trim()
        } else if self_closing {
            raw_inner[..raw_inner.len() - 1].trim()
        } else {
            raw_inner
        };

        let tag_name: String = body
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect::<String>()
            .to_ascii_lowercase();
        let orig_attrs = if is_closing {
            ""
        } else {
            let trimmed_orig = orig_inner.trim_end_matches('/').trim();
            trimmed_orig
                .get(tag_name.len()..)
                .map(str::trim)
                .unwrap_or("")
        };

        if tag_name.is_empty() {
            errors.push(TemplateDiagnostic::error(
                start_line,
                start_col,
                "无效的 HTML 标签名",
                target,
            ));
            continue;
        }

        let allowed = if rich_mode {
            is_rich_allowed_tag(&tag_name)
        } else {
            is_standard_allowed_tag(&tag_name)
        };

        if is_closing {
            if is_void_tag(&tag_name) {
                errors.push(TemplateDiagnostic::error(
                    start_line,
                    start_col,
                    format!(
                        "自闭合空标签 `<{}>` 不需要闭合标签 `</{}>`",
                        tag_name, tag_name
                    ),
                    target,
                ));
                continue;
            }
            if let Some(pos) = stack.iter().rposition(|e| e.tag == tag_name) {
                if pos != stack.len() - 1 {
                    let top = &stack[stack.len() - 1];
                    errors.push(TemplateDiagnostic::error(
                        start_line,
                        start_col,
                        format!(
                            "错位的闭合标签 `</{}>`，当前待闭合标签为 `<{}>`（第 {} 行）",
                            tag_name, top.tag, top.line
                        ),
                        target,
                    ));
                }
                stack.truncate(pos);
            } else {
                let msg = if !allowed {
                    format!(
                        "不支持的 {} 标签 `</{}>`",
                        if rich_mode {
                            "Telegram Rich HTML"
                        } else {
                            "Telegram 普通 HTML"
                        },
                        tag_name
                    )
                } else {
                    format!("多余的闭合标签 `</{}>`，没有对应的开始标签", tag_name)
                };
                errors.push(TemplateDiagnostic::error(
                    start_line, start_col, msg, target,
                ));
            }
            continue;
        }

        if !allowed {
            let hint = if !rich_mode
                && matches!(
                    tag_name.as_str(),
                    "table"
                        | "tr"
                        | "td"
                        | "th"
                        | "details"
                        | "summary"
                        | "p"
                        | "hr"
                        | "br"
                        | "mark"
                        | "footer"
                        | "h1"
                        | "h2"
                        | "h3"
                ) {
                format!(
                    "普通消息 HTML 不支持 `<{}>`（请切换到 Rich Message 模板使用）",
                    tag_name
                )
            } else {
                format!(
                    "不支持的 {} 标签 `<{}>`",
                    if rich_mode {
                        "Telegram Rich HTML"
                    } else {
                        "Telegram 普通 HTML"
                    },
                    tag_name
                )
            };
            errors.push(TemplateDiagnostic::error(
                start_line, start_col, hint, target,
            ));
            if !self_closing && !is_void_tag(&tag_name) {
                stack.push(OpenTagEntry {
                    tag: tag_name,
                    line: start_line,
                    is_allowed: false,
                });
            }
            continue;
        }

        // Rich HTML table cell constraint: no block tags inside <td>/<th>
        if rich_mode && is_rich_block_tag(&tag_name) {
            if let Some(cell) = stack.iter().rev().find(|e| e.tag == "td" || e.tag == "th") {
                errors.push(TemplateDiagnostic::error(
                    start_line,
                    start_col,
                    format!(
                        "表格单元格 `<{}>` 内不允许嵌套块级标签 `<{}>`（Telegram Rich HTML 规范限制）",
                        cell.tag, tag_name
                    ),
                    target,
                ));
            }
        }

        if !rich_mode && tag_name == "span" {
            let cls = extract_attr_value(orig_attrs, "class").unwrap_or_default();
            if !cls.split_whitespace().any(|c| c == "tg-spoiler") {
                errors.push(TemplateDiagnostic::error(
                    start_line,
                    start_col,
                    "Telegram 普通 HTML 中 `<span>` 仅支持 `class=\"tg-spoiler\"`",
                    target,
                ));
            }
        }

        if tag_name == "a" {
            if let Some(href) = extract_attr_value(orig_attrs, "href") {
                if !is_safe_href(&href) {
                    errors.push(TemplateDiagnostic::error(
                        start_line,
                        start_col,
                        format!(
                            "`<a>` 链接协议不受支持：`{}`（仅允许 http / https / tg / mailto）",
                            href
                        ),
                        target,
                    ));
                }
            } else {
                warnings.push(TemplateDiagnostic::warning(
                    start_line,
                    start_col,
                    "`<a>` 标签缺少 `href` 属性，链接将不可点击",
                    target,
                ));
            }
        }

        if rich_mode && tag_name == "tg-button" {
            if let Some(btn_url) = extract_attr_value(orig_attrs, "url") {
                if !is_safe_href(&btn_url) {
                    errors.push(TemplateDiagnostic::error(
                        start_line,
                        start_col,
                        format!(
                            "`<tg-button>` 链接协议不受支持：`{}`（仅允许 http / https / tg / mailto）",
                            btn_url
                        ),
                        target,
                    ));
                }
            }
        }

        // Non-blocking typography & theme tips for Rich HTML headings
        if rich_mode && is_heading_tag(&tag_name) {
            warnings.push(TemplateDiagnostic::warning(
                start_line,
                start_col,
                format!(
                    "`<{}>` 在部分客户端易显示过大或衬线体；如需紧凑卡片风格可改用 `<p><b>...</b></p>`",
                    tag_name
                ),
                target,
            ));
        }
        if rich_mode && tag_name == "blockquote" {
            warnings.push(TemplateDiagnostic::warning(
                start_line,
                start_col,
                "`<blockquote>` 在深浅主题下可能与表格反差较大；卡片式排版也可考虑 `<details>` 或 `<p>`",
                target,
            ));
        }

        if !self_closing && !is_void_tag(&tag_name) {
            stack.push(OpenTagEntry {
                tag: tag_name,
                line: start_line,
                is_allowed: true,
            });
        }
    }

    for entry in stack {
        if entry.is_allowed {
            errors.push(TemplateDiagnostic::error(
                entry.line,
                1,
                format!("标签 `<{}>` 未闭合，缺少 `</{}>`", entry.tag, entry.tag),
                target,
            ));
        }
    }

    if check_max_len {
        let char_count = src.chars().count();
        if char_count > max_len_limit {
            let byte_off = src
                .char_indices()
                .nth(max_len_limit)
                .map(|(idx, _)| idx)
                .unwrap_or(src.len());
            let (l, c) = offset_to_line_col(src, byte_off);
            if rich_mode {
                errors.push(TemplateDiagnostic::error(
                    l,
                    c,
                    format!(
                        "Telegram Rich HTML 渲染后超出 {} 字符上限（当前 {} 字符）",
                        max_len_limit, char_count
                    ),
                    target,
                ));
            } else {
                warnings.push(TemplateDiagnostic::warning(
                    l,
                    c,
                    format!(
                        "渲染结果超出单条上限 {} 字符（当前 {} 字符），发送时将自动分段",
                        max_len_limit, char_count
                    ),
                    target,
                ));
            }
        }
    }

    (errors, warnings)
}

pub fn validate_telegram_rich_html(
    src: &str,
    is_template_draft: bool,
    check_max_len: bool,
) -> (Vec<TemplateDiagnostic>, Vec<TemplateDiagnostic>) {
    validate_html_impl(
        src,
        true,
        "rich",
        is_template_draft,
        check_max_len,
        TELEGRAM_RICH_HTML_MAX_CHARS,
    )
}

pub fn validate_telegram_standard_html(
    src: &str,
    is_template_draft: bool,
    check_max_len: bool,
    max_limit: usize,
) -> (Vec<TemplateDiagnostic>, Vec<TemplateDiagnostic>) {
    validate_html_impl(
        src,
        false,
        "standard",
        is_template_draft,
        check_max_len,
        max_limit,
    )
}

#[cfg(test)]
mod tests {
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
}
