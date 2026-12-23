mod context;
mod html;
mod links;
mod markdown_v2;
mod rich_markdown;

#[cfg(test)]
mod tests;

pub(super) use context::build_emby_common_vars;
pub(crate) use html::{
    render_emby_telegram_html, render_emby_telegram_html_with_mp, render_emby_telegram_rich_html,
    render_emby_telegram_rich_html_with_mp,
};
pub(super) use links::{resolve_emby_imdb_url, resolve_emby_play_url, resolve_emby_tmdb_url};
pub(crate) use markdown_v2::{
    render_emby_telegram_markdown_v2, render_emby_telegram_markdown_v2_with_mp,
};
pub(crate) use rich_markdown::render_emby_telegram_rich_markdown;
