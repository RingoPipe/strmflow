mod scanner;
mod state;
mod tag_rules;
mod validator;

use super::{TemplateDiagnostic, TELEGRAM_RICH_HTML_MAX_CHARS};
use validator::validate_html_impl;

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
