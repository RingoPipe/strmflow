mod html_downgrade;
mod markdown_v2;
mod render;
mod whitespace;

#[cfg(test)]
mod tests;

pub(crate) use html_downgrade::downgrade_rich_html_to_legacy_html;
pub(crate) use markdown_v2::html_to_telegram_markdown_v2;
pub(crate) use render::render_template_str;
pub(super) use render::render_template_with_escaper;
#[cfg(test)]
pub(super) use render::{resolve_if_blocks, MAX_RENDERED_TEMPLATE_CHARS};
pub(super) use whitespace::collapse_excess_blank_lines;
