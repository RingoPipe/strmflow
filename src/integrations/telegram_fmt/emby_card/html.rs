use super::super::presets::{preset_template_for, rich_html_preset_template_for};
use super::super::template::render_template_str;
use super::super::MpNamingTemplates;
use super::context::{build_emby_common_vars, emby_raw_html_vars};
use crate::integrations::notifications::EmbyMediaNotifyCard;
use crate::models::TelegramChannelConfig;

pub(crate) fn render_emby_telegram_html(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
) -> String {
    render_emby_telegram_html_with_mp(tg, card, MpNamingTemplates::default())
}

pub(crate) fn render_emby_telegram_html_with_mp(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
    mp: MpNamingTemplates<'_>,
) -> String {
    let (vars, _) = build_emby_common_vars(card, false, mp);
    let raw_html_vars = emby_raw_html_vars();
    let custom = tg
        .custom_templates
        .get("emby_event")
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let tpl = custom.unwrap_or_else(|| preset_template_for(&tg.template_preset, "emby_event"));
    render_template_str(tpl, &vars, &raw_html_vars)
}

pub(crate) fn render_emby_telegram_rich_html(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
    include_inline_poster: bool,
) -> String {
    render_emby_telegram_rich_html_with_mp(
        tg,
        card,
        include_inline_poster,
        MpNamingTemplates::default(),
    )
}

pub(crate) fn render_emby_telegram_rich_html_with_mp(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
    include_inline_poster: bool,
    mp: MpNamingTemplates<'_>,
) -> String {
    let (vars, _) = build_emby_common_vars(card, include_inline_poster, mp);
    let raw_html_vars = emby_raw_html_vars();
    let custom = tg
        .custom_rich_templates
        .get("emby_event")
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            tg.custom_templates
                .get("emby_event")
                .map(String::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        });
    let tpl =
        custom.unwrap_or_else(|| rich_html_preset_template_for(&tg.template_preset, "emby_event"));
    let rendered = render_template_str(tpl, &vars, &raw_html_vars);
    if include_inline_poster && !rendered.to_ascii_lowercase().contains("<img") {
        format!(
            "<img src=\"tg://photo?id=poster\" alt=\"海报\"/>\n{}",
            rendered
        )
    } else {
        rendered
    }
}
