use super::{offset_to_line_col, TemplateDiagnostic, TELEGRAM_TEMPLATE_MAX_CHARS};

/// Replaces `{{#if ...}}`, `{{else}}`, `{{/if}}`, and `{{var}}` tokens with same-length spaces
/// (preserving newlines) so HTML validation reports exact 1-based line and column offsets.
pub(super) fn strip_template_tokens_preserving_positions(src: &str) -> String {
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
    let char_count = src.chars().count();
    if char_count > TELEGRAM_TEMPLATE_MAX_CHARS {
        errors.push(TemplateDiagnostic::error(
            1,
            1,
            format!(
                "模板长度超出 {} 字符上限（当前 {} 字符）",
                TELEGRAM_TEMPLATE_MAX_CHARS, char_count
            ),
            target,
        ));
        return errors;
    }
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
