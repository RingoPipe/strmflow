mod chunking;
mod emby_card;
mod escaping;
mod generic;
mod keyboard;
mod presets;
mod studio;
mod sync_details;
mod sync_render;
mod template;

#[cfg(test)]
mod tests;

use crate::models::MoviePilotConfig;

pub(crate) use chunking::{split_telegram_html_chunks, split_telegram_markdown_v2_chunks};
pub(crate) use emby_card::{
    render_emby_telegram_html, render_emby_telegram_html_with_mp, render_emby_telegram_markdown_v2,
    render_emby_telegram_markdown_v2_with_mp, render_emby_telegram_rich_html,
    render_emby_telegram_rich_html_with_mp, render_emby_telegram_rich_markdown,
};
#[allow(unused_imports)]
pub(crate) use escaping::{
    escape_telegram_html, escape_telegram_markdown_v2, escape_telegram_markdown_v2_code,
    strip_telegram_html, strip_telegram_markdown_v2,
};
pub(crate) use generic::{
    is_structured_telegram_category, render_generic_telegram_html,
    render_generic_telegram_markdown_v2, render_generic_telegram_rich_html,
    render_generic_telegram_rich_markdown, render_test_telegram_message,
};
#[allow(unused_imports)]
pub(crate) use keyboard::{
    build_emby_event_inline_keyboard, build_emby_event_inline_keyboard_with_mp,
    build_emby_inline_keyboard, build_generic_event_inline_keyboard,
    build_sync_event_inline_keyboard, build_sync_event_inline_keyboard_with_mp,
};
#[allow(unused_imports)]
pub(crate) use presets::{preset_template_for, rich_html_preset_template_for};
#[allow(unused_imports)]
pub use studio::{
    build_telegram_studio_samples, TelegramStudioSample, TelegramStudioScenarioPreview,
};
pub use studio::{
    transpile_standard_to_rich_html, validate_telegram_template_draft,
    TelegramTemplateValidationResult,
};
pub(crate) use sync_details::{
    format_compact_stats, format_duration_compact, format_sync_folder_label,
    format_tree_summary_plain, friendly_sync_mode_label,
};
pub(crate) use sync_render::{
    render_sync_telegram_html, render_sync_telegram_html_with_mp, render_sync_telegram_markdown_v2,
    render_sync_telegram_markdown_v2_with_mp, render_sync_telegram_rich_html,
    render_sync_telegram_rich_html_with_mp, render_sync_telegram_rich_markdown_with_mp,
};
#[allow(unused_imports)]
pub(crate) use template::{
    downgrade_rich_html_to_legacy_html, html_to_telegram_markdown_v2, render_template_str,
};

pub(crate) const TELEGRAM_CAPTION_SAFE_CHARS: usize = 1000;
pub(crate) const TELEGRAM_MESSAGE_SAFE_CHARS: usize = 3900;
pub(crate) const TELEGRAM_RICH_SAFE_CHARS: usize = 32000;
const TELEGRAM_OVERVIEW_MAX_CHARS: usize = 260;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct MpNamingTemplates<'a> {
    pub movie: &'a str,
    pub tv: &'a str,
}

impl<'a> MpNamingTemplates<'a> {
    pub(crate) fn from_config(mp: &'a MoviePilotConfig) -> Self {
        Self {
            movie: mp.movie_rename_format.as_str(),
            tv: mp.tv_rename_format.as_str(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TelegramFormatMode {
    RichHtml,
    RichMarkdown,
    Html,
    MarkdownV2,
    Plain,
}

impl TelegramFormatMode {
    pub(crate) fn from_config(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "rich" | "rich_html" | "rich-html" => Self::RichHtml,
            "rich_markdown" | "rich-markdown" | "rich_md" => Self::RichMarkdown,
            "markdown" | "markdownv2" | "markdown_v2" | "md" => Self::MarkdownV2,
            "plain" | "text" => Self::Plain,
            _ => Self::Html,
        }
    }

    pub(crate) fn is_rich(self) -> bool {
        matches!(self, Self::RichHtml | Self::RichMarkdown)
    }

    pub(crate) fn display_label(self) -> &'static str {
        match self {
            Self::RichHtml | Self::RichMarkdown => "Rich Message",
            Self::Html | Self::MarkdownV2 => "普通消息",
            Self::Plain => "纯文本",
        }
    }
}

pub(crate) fn preset_display_label(preset: &str) -> &'static str {
    match preset.trim() {
        "detailed" => "完整详情",
        "minimal" => "极简速报",
        "emby_card" => "影院画报风",
        _ => "精简卡片",
    }
}
