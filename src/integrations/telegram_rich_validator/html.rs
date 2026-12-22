use super::rules::{
    extract_attr_value, is_heading_tag, is_rich_allowed_tag, is_rich_block_tag,
    is_rich_only_hint_tag, is_safe_href, is_standard_allowed_tag, is_void_tag,
};
use super::template::strip_template_tokens_preserving_positions;
use super::{offset_to_line_col, TemplateDiagnostic, TELEGRAM_RICH_HTML_MAX_CHARS};

#[derive(Debug, Clone)]
struct OpenTagEntry {
    tag: String,
    line: usize,
    is_allowed: bool,
}

struct HtmlValidationState<'a> {
    rich_mode: bool,
    target: &'a str,
    stack: Vec<OpenTagEntry>,
    errors: Vec<TemplateDiagnostic>,
    warnings: Vec<TemplateDiagnostic>,
}

impl<'a> HtmlValidationState<'a> {
    fn new(rich_mode: bool, target: &'a str) -> Self {
        Self {
            rich_mode,
            target,
            stack: Vec::new(),
            errors: Vec::new(),
            warnings: Vec::new(),
        }
    }

    fn mode_label(&self) -> &'static str {
        if self.rich_mode {
            "Telegram Rich HTML"
        } else {
            "Telegram 普通 HTML"
        }
    }

    fn handle_closing_tag(&mut self, tag_name: &str, allowed: bool, line: usize, col: usize) {
        if is_void_tag(tag_name) {
            self.errors.push(TemplateDiagnostic::error(
                line,
                col,
                format!(
                    "自闭合空标签 `<{}>` 不需要闭合标签 `</{}>`",
                    tag_name, tag_name
                ),
                self.target,
            ));
            return;
        }
        if let Some(pos) = self.stack.iter().rposition(|e| e.tag == tag_name) {
            if pos != self.stack.len() - 1 {
                let top = &self.stack[self.stack.len() - 1];
                self.errors.push(TemplateDiagnostic::error(
                    line,
                    col,
                    format!(
                        "错位的闭合标签 `</{}>`，当前待闭合标签为 `<{}>`（第 {} 行）",
                        tag_name, top.tag, top.line
                    ),
                    self.target,
                ));
            }
            self.stack.truncate(pos);
        } else {
            let msg = if !allowed {
                format!("不支持的 {} 标签 `</{}>`", self.mode_label(), tag_name)
            } else {
                format!("多余的闭合标签 `</{}>`，没有对应的开始标签", tag_name)
            };
            self.errors
                .push(TemplateDiagnostic::error(line, col, msg, self.target));
        }
    }

    fn handle_disallowed_tag(
        &mut self,
        tag_name: String,
        self_closing: bool,
        line: usize,
        col: usize,
    ) {
        let hint = if !self.rich_mode && is_rich_only_hint_tag(&tag_name) {
            format!(
                "普通消息 HTML 不支持 `<{}>`（请切换到 Rich Message 模板使用）",
                tag_name
            )
        } else {
            format!("不支持的 {} 标签 `<{}>`", self.mode_label(), tag_name)
        };
        self.errors
            .push(TemplateDiagnostic::error(line, col, hint, self.target));
        if !self_closing && !is_void_tag(&tag_name) {
            self.stack.push(OpenTagEntry {
                tag: tag_name,
                line,
                is_allowed: false,
            });
        }
    }

    fn validate_opening_tag_rules(
        &mut self,
        tag_name: &str,
        orig_attrs: &str,
        line: usize,
        col: usize,
    ) {
        // Rich HTML table cell constraint: no block tags inside <td>/<th>
        if self.rich_mode && is_rich_block_tag(tag_name) {
            if let Some(cell) = self
                .stack
                .iter()
                .rev()
                .find(|e| e.tag == "td" || e.tag == "th")
            {
                self.errors.push(TemplateDiagnostic::error(
                    line,
                    col,
                    format!(
                        "表格单元格 `<{}>` 内不允许嵌套块级标签 `<{}>`（Telegram Rich HTML 规范限制）",
                        cell.tag, tag_name
                    ),
                    self.target,
                ));
            }
        }

        if !self.rich_mode && tag_name == "span" {
            let cls = extract_attr_value(orig_attrs, "class").unwrap_or_default();
            if !cls.split_whitespace().any(|c| c == "tg-spoiler") {
                self.errors.push(TemplateDiagnostic::error(
                    line,
                    col,
                    "Telegram 普通 HTML 中 `<span>` 仅支持 `class=\"tg-spoiler\"`",
                    self.target,
                ));
            }
        }

        if tag_name == "a" {
            if let Some(href) = extract_attr_value(orig_attrs, "href") {
                if !is_safe_href(&href) {
                    self.errors.push(TemplateDiagnostic::error(
                        line,
                        col,
                        format!(
                            "`<a>` 链接协议不受支持：`{}`（仅允许 http / https / tg / mailto）",
                            href
                        ),
                        self.target,
                    ));
                }
            } else {
                self.warnings.push(TemplateDiagnostic::warning(
                    line,
                    col,
                    "`<a>` 标签缺少 `href` 属性，链接将不可点击",
                    self.target,
                ));
            }
        }

        if self.rich_mode && tag_name == "tg-button" {
            if let Some(btn_url) = extract_attr_value(orig_attrs, "url") {
                if !is_safe_href(&btn_url) {
                    self.errors.push(TemplateDiagnostic::error(
                        line,
                        col,
                        format!(
                            "`<tg-button>` 链接协议不受支持：`{}`（仅允许 http / https / tg / mailto）",
                            btn_url
                        ),
                        self.target,
                    ));
                }
            }
        }

        // Non-blocking typography & theme tips for Rich HTML headings
        if self.rich_mode && is_heading_tag(tag_name) {
            self.warnings.push(TemplateDiagnostic::warning(
                line,
                col,
                format!(
                    "`<{}>` 在部分客户端易显示过大或衬线体；如需紧凑卡片风格可改用 `<p><b>...</b></p>`",
                    tag_name
                ),
                self.target,
            ));
        }
        if self.rich_mode && tag_name == "blockquote" {
            self.warnings.push(TemplateDiagnostic::warning(
                line,
                col,
                "`<blockquote>` 在深浅主题下可能与表格反差较大；卡片式排版也可考虑 `<details>` 或 `<p>`",
                self.target,
            ));
        }
    }

    fn report_unclosed_tags(&mut self) {
        for entry in self.stack.drain(..) {
            if entry.is_allowed {
                self.errors.push(TemplateDiagnostic::error(
                    entry.line,
                    1,
                    format!("标签 `<{}>` 未闭合，缺少 `</{}>`", entry.tag, entry.tag),
                    self.target,
                ));
            }
        }
    }

    fn check_max_length(&mut self, src: &str, max_len_limit: usize) {
        let char_count = src.chars().count();
        if char_count <= max_len_limit {
            return;
        }
        let byte_off = src
            .char_indices()
            .nth(max_len_limit)
            .map(|(idx, _)| idx)
            .unwrap_or(src.len());
        let (l, c) = offset_to_line_col(src, byte_off);
        if self.rich_mode {
            self.errors.push(TemplateDiagnostic::error(
                l,
                c,
                format!(
                    "Telegram Rich HTML 渲染后超出 {} 字符上限（当前 {} 字符）",
                    max_len_limit, char_count
                ),
                self.target,
            ));
        } else {
            self.warnings.push(TemplateDiagnostic::warning(
                l,
                c,
                format!(
                    "渲染结果超出单条上限 {} 字符（当前 {} 字符），发送时将自动分段",
                    max_len_limit, char_count
                ),
                self.target,
            ));
        }
    }
}

/// Scans forward from `open_idx` (`<`) to the matching `>`, respecting quoted attribute values.
fn scan_tag_end(bytes: &[u8], open_idx: usize) -> Option<usize> {
    let mut j = open_idx + 1;
    let mut quote: Option<u8> = None;
    while j < bytes.len() {
        let b = bytes[j];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            return Some(j);
        } else if b == b'<' {
            return None;
        }
        j += 1;
    }
    None
}

fn validate_html_impl(
    src: &str,
    rich_mode: bool,
    target: &str,
    is_template_draft: bool,
    check_max_len: bool,
    max_len_limit: usize,
) -> (Vec<TemplateDiagnostic>, Vec<TemplateDiagnostic>) {
    let mut state = HtmlValidationState::new(rich_mode, target);
    if src.trim().is_empty() {
        return (state.errors, state.warnings);
    }

    let scan_src = if is_template_draft {
        strip_template_tokens_preserving_positions(src)
    } else {
        src.to_string()
    };

    let bytes = scan_src.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let (start_line, start_col) = offset_to_line_col(src, i);

        if scan_src[i..].starts_with("<!--") {
            if let Some(end_rel) = scan_src[i + 4..].find("-->") {
                if !rich_mode {
                    state.errors.push(TemplateDiagnostic::error(
                        start_line,
                        start_col,
                        "Telegram 普通 HTML 不支持 `<!-- ... -->` 注释，请删除注释",
                        target,
                    ));
                }
                i = i + 4 + end_rel + 3;
                continue;
            }
            state.errors.push(TemplateDiagnostic::error(
                start_line,
                start_col,
                "HTML 注释未闭合，缺少 `-->`",
                target,
            ));
            break;
        }

        let Some(j) = scan_tag_end(bytes, i) else {
            // Standalone `<` (e.g. comparison `x < 5` inside prose)
            let next_ch = scan_src[i + 1..].chars().next();
            if next_ch.is_some_and(|c| c.is_ascii_alphabetic() || c == '/') {
                state.errors.push(TemplateDiagnostic::error(
                    start_line,
                    start_col,
                    "HTML 标签缺少闭合 `>`",
                    target,
                ));
            } else {
                state.errors.push(TemplateDiagnostic::error(
                    start_line,
                    start_col,
                    "正文中存在未转义的 `<`，在 Telegram HTML 中应写为 `&lt;`",
                    target,
                ));
            }
            i += 1;
            continue;
        };

        let raw_inner = scan_src[i + 1..j].trim();
        let orig_inner = src.get(i + 1..j).map(str::trim).unwrap_or(raw_inner);
        i = j + 1;

        if raw_inner.is_empty() {
            state.errors.push(TemplateDiagnostic::error(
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
            state.errors.push(TemplateDiagnostic::error(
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
            state.handle_closing_tag(&tag_name, allowed, start_line, start_col);
            continue;
        }

        if !allowed {
            state.handle_disallowed_tag(tag_name, self_closing, start_line, start_col);
            continue;
        }

        state.validate_opening_tag_rules(&tag_name, orig_attrs, start_line, start_col);

        if !self_closing && !is_void_tag(&tag_name) {
            state.stack.push(OpenTagEntry {
                tag: tag_name,
                line: start_line,
                is_allowed: true,
            });
        }
    }

    state.report_unclosed_tags();

    if check_max_len {
        state.check_max_length(src, max_len_limit);
    }

    (state.errors, state.warnings)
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
