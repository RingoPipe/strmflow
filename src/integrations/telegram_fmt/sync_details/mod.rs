mod grouping;
mod html;
mod labels;
mod markdown;

pub(crate) use grouping::format_tree_summary_plain;
pub(super) use grouping::{format_sync_changes_diff_text, group_sync_events};
pub(super) use html::{
    format_sync_changes_diff_rich_html, format_sync_details_html,
    format_sync_details_rich_table_html,
};
pub(crate) use labels::{
    format_compact_stats, format_duration_compact, format_sync_folder_label,
    friendly_sync_mode_label,
};
pub(super) use markdown::{
    format_sync_details_markdown_v2, format_sync_details_rich_markdown,
    format_sync_details_rich_table_markdown, wrap_markdown_v2_blockquote,
};
