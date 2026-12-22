use super::super::rules::{is_rich_only_hint_tag, is_void_tag};
use super::super::{offset_to_line_col, TemplateDiagnostic};

#[derive(Debug, Clone)]
pub(super) struct OpenTagEntry {
    pub(super) tag: String,
    pub(super) line: usize,
    pub(super) is_allowed: bool,
}

pub(super) struct HtmlValidationState<'a> {
    pub(super) rich_mode: bool,
    pub(super) target: &'a str,
    pub(super) stack: Vec<OpenTagEntry>,
    pub(super) errors: Vec<TemplateDiagnostic>,
    pub(super) warnings: Vec<TemplateDiagnostic>,
}

impl<'a> HtmlValidationState<'a> {
    pub(super) fn new(rich_mode: bool, target: &'a str) -> Self {
        Self {
            rich_mode,
            target,
            stack: Vec::new(),
            errors: Vec::new(),
            warnings: Vec::new(),
        }
    }

    pub(super) fn mode_label(&self) -> &'static str {
        if self.rich_mode {
            "Telegram Rich HTML"
        } else {
            "Telegram 普通 HTML"
        }
    }

    pub(super) fn handle_closing_tag(
        &mut self,
        tag_name: &str,
        allowed: bool,
        line: usize,
        col: usize,
    ) {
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

    pub(super) fn handle_disallowed_tag(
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

    pub(super) fn report_unclosed_tags(&mut self) {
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

    pub(super) fn check_max_length(&mut self, src: &str, max_len_limit: usize) {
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
