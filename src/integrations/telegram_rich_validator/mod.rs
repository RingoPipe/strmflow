mod html;
mod rules;
mod template;

#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};

pub use html::{validate_telegram_rich_html, validate_telegram_standard_html};
pub use template::validate_template_syntax;

pub const TELEGRAM_TEMPLATE_MAX_CHARS: usize = 65_536;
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

pub(super) fn offset_to_line_col(src: &str, byte_offset: usize) -> (usize, usize) {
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
