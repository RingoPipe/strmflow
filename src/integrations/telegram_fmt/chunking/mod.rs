mod html;
mod markdown;
mod tags;

pub(crate) use html::split_telegram_html_chunks;
pub(crate) use markdown::split_telegram_markdown_v2_chunks;
#[allow(unused_imports)]
pub(super) use tags::{update_tag_stack_for_segment, OpenHtmlTag};
