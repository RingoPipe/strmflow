use super::super::escaping::{
    escape_rich_markdown_inline, escape_telegram_html, escape_telegram_markdown_v2,
    format_tg_time_html, format_tg_time_markdown_v2,
};
use super::super::sync_details::wrap_markdown_v2_blockquote;
use super::super::{preset_display_label, TelegramFormatMode};
use crate::models::TelegramChannelConfig;
use chrono::Local;

/// Builds a mode-aware connectivity test message.
pub(crate) fn render_test_telegram_message(
    tg: &TelegramChannelConfig,
    title: &str,
    content: &str,
) -> (TelegramFormatMode, String) {
    let mode = TelegramFormatMode::from_config(&tg.parse_mode);
    let mode_label = mode.display_label();
    let preset_label = preset_display_label(&tg.template_preset);
    let now = Local::now();
    let unix_ts = now.timestamp();
    let ts = now.format("%Y-%m-%d %H:%M:%S").to_string();
    let ts_html = format_tg_time_html(unix_ts, &ts);
    let ts_md = format_tg_time_markdown_v2(unix_ts, &ts);

    let body = match mode {
        TelegramFormatMode::RichHtml => format!(
            "<p><b>🔔 {}</b> · 连通正常</p>\n\
             <table bordered striped compact>\n\
             <tr><td>⚙️\u{00A0}模式</td><td><b>{}</b> · 🎨 <b>{}</b></td></tr>\n\
             <tr><td>📋\u{00A0}说明</td><td>{}</td></tr>\n\
             </table>\n\
             <pre><code class=\"language-diff\">📁 示例番剧 (2026) / Season 1\n+ S01E01.strm\n- 旧版样片.strm</code></pre>\n\
             <footer>🕒 {} · StrmFlow</footer>",
            escape_telegram_html(title),
            escape_telegram_html(mode_label),
            escape_telegram_html(preset_label),
            escape_telegram_html(content),
            ts_html
        ),
        TelegramFormatMode::RichMarkdown => format!(
            "**🔔 {}** · 连通正常\n\n\
             模式：{} · 预设：{}\n\n\
             {}\n\n\
             ```diff\n📁 示例番剧 (2026) / Season 1\n+ S01E01.strm\n- 旧版样片.strm\n```\n\n\
             ---\n*🕒 {} · StrmFlow*",
            escape_rich_markdown_inline(title),
            mode_label,
            preset_label,
            content,
            ts
        ),
        TelegramFormatMode::Html => format!(
            "<b>🔔 {}</b>\n\n\
             ⚙️ 模式：{} · 🎨 预设：{}\n\
             {}\n\n\
             <pre><code class=\"language-diff\">📁 示例番剧 (2026) / Season 1\n+ S01E01.strm\n- 旧版样片.strm</code></pre>\n\n\
             <i>🕒 {}</i>",
            escape_telegram_html(title),
            escape_telegram_html(mode_label),
            escape_telegram_html(preset_label),
            escape_telegram_html(content),
            ts_html
        ),
        TelegramFormatMode::MarkdownV2 => {
            let q = vec![
                escape_telegram_markdown_v2(content),
                format!(
                    "*{}*",
                    escape_telegram_markdown_v2("示例番剧 (2026) / Season 1")
                ),
                "\\+\u{00A0}`S01E01.strm`".to_string(),
                "\\-\u{00A0}`旧版样片.strm`".to_string(),
            ];
            format!(
                "*🔔 {}*\n\n模式：{} · 预设：{}\n\n{}\n\n_🕒 {}_",
                escape_telegram_markdown_v2(title),
                escape_telegram_markdown_v2(mode_label),
                escape_telegram_markdown_v2(preset_label),
                wrap_markdown_v2_blockquote(&q, false),
                ts_md
            )
        }
        TelegramFormatMode::Plain => {
            format!(
                "{}\n模式：{} · 预设：{}\n\n{}\n\n{}",
                title, mode_label, preset_label, content, ts
            )
        }
    };
    (mode, body)
}
