mod context;
mod html;
mod markdown_v2;
mod rich_markdown;

#[cfg(test)]
mod tests;

pub(super) use context::build_sync_common_vars;
pub(crate) use html::{
    render_sync_telegram_html, render_sync_telegram_html_with_mp, render_sync_telegram_rich_html,
    render_sync_telegram_rich_html_with_mp,
};
pub(crate) use markdown_v2::{
    render_sync_telegram_markdown_v2, render_sync_telegram_markdown_v2_with_mp,
};
pub(crate) use rich_markdown::render_sync_telegram_rich_markdown_with_mp;
