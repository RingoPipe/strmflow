use super::super::rules::{extract_attr_value, is_heading_tag, is_rich_block_tag, is_safe_href};
use super::super::TemplateDiagnostic;
use super::state::HtmlValidationState;

impl<'a> HtmlValidationState<'a> {
    pub(super) fn validate_opening_tag_rules(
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
}
