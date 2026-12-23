mod alert_table;
mod render;
mod test_message;
mod vars;

pub(crate) use render::{
    is_structured_telegram_category, render_generic_telegram_html,
    render_generic_telegram_markdown_v2, render_generic_telegram_rich_html,
    render_generic_telegram_rich_markdown,
};
pub(crate) use test_message::render_test_telegram_message;
pub(super) use vars::build_generic_vars;
