use super::super::rules::{is_rich_allowed_tag, is_standard_allowed_tag, is_void_tag};
use super::super::template::strip_template_tokens_preserving_positions;
use super::super::{offset_to_line_col, TemplateDiagnostic};
use super::scanner::{parse_tag, scan_tag_end};
use super::state::{HtmlValidationState, OpenTagEntry};
use std::borrow::Cow;

pub(super) fn validate_html_impl(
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

    let scan_src: Cow<'_, str> = if is_template_draft {
        Cow::Owned(strip_template_tokens_preserving_positions(src))
    } else {
        Cow::Borrowed(src)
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

        let parsed = parse_tag(raw_inner, orig_inner);
        if parsed.name.is_empty() {
            state.errors.push(TemplateDiagnostic::error(
                start_line,
                start_col,
                "无效的 HTML 标签名",
                target,
            ));
            continue;
        }

        let allowed = if rich_mode {
            is_rich_allowed_tag(&parsed.name)
        } else {
            is_standard_allowed_tag(&parsed.name)
        };

        if parsed.is_closing {
            state.handle_closing_tag(&parsed.name, allowed, start_line, start_col);
            continue;
        }

        if !allowed {
            state.handle_disallowed_tag(parsed.name, parsed.self_closing, start_line, start_col);
            continue;
        }

        state.validate_opening_tag_rules(&parsed.name, parsed.orig_attrs, start_line, start_col);

        if !parsed.self_closing && !is_void_tag(&parsed.name) {
            state.stack.push(OpenTagEntry {
                tag: parsed.name,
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
