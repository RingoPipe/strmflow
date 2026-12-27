use super::super::emby_card::{render_emby_telegram_html, render_emby_telegram_rich_html};
use super::super::generic::{render_generic_telegram_html, render_generic_telegram_rich_html};
use super::super::presets::{preset_template_for, rich_html_preset_template_for};
use super::super::sync_render::{render_sync_telegram_html, render_sync_telegram_rich_html};
use super::samples::{build_telegram_studio_samples, TelegramStudioSample};
use crate::integrations::telegram_rich_validator::{
    validate_telegram_rich_html, validate_telegram_standard_html, validate_template_syntax,
    TemplateDiagnostic, TELEGRAM_EMBY_CAPTION_MAX_CHARS, TELEGRAM_STANDARD_HTML_MAX_CHARS,
};
use crate::models::TelegramChannelConfig;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramStudioScenarioPreview {
    pub scenario: String,
    pub label: String,
    pub standard_html: String,
    pub rich_html: String,
    pub has_poster: bool,
    pub has_buttons: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramTemplateValidationResult {
    pub valid: bool,
    pub standard_errors: Vec<TemplateDiagnostic>,
    pub rich_errors: Vec<TemplateDiagnostic>,
    pub warnings: Vec<TemplateDiagnostic>,
    pub previews: Vec<TelegramStudioScenarioPreview>,
}

fn render_sample_outputs(
    eff_event: &str,
    tg_draft: &TelegramChannelConfig,
    sample: &TelegramStudioSample,
) -> (String, String, bool, bool) {
    match eff_event {
        "realtime_strm" | "sync_task" => {
            let Some(stats) = sample.sync_stats.as_ref() else {
                return (String::new(), String::new(), false, false);
            };
            (
                render_sync_telegram_html(tg_draft, eff_event, stats, &sample.sync_events),
                render_sync_telegram_rich_html(tg_draft, eff_event, stats, &sample.sync_events),
                false,
                false,
            )
        }
        "emby_event" => {
            let Some(card) = sample.emby_card.as_ref() else {
                return (String::new(), String::new(), false, false);
            };
            (
                render_emby_telegram_html(tg_draft, card),
                render_emby_telegram_rich_html(tg_draft, card, false),
                true,
                true,
            )
        }
        _ => (
            render_generic_telegram_html(
                tg_draft,
                eff_event,
                &sample.generic_title,
                &sample.generic_content,
            ),
            render_generic_telegram_rich_html(
                tg_draft,
                eff_event,
                &sample.generic_title,
                &sample.generic_content,
            ),
            false,
            false,
        ),
    }
}

fn append_rendered_diagnostics(
    target: &str,
    sample_label: &str,
    r_errs: Vec<TemplateDiagnostic>,
    r_warns: Vec<TemplateDiagnostic>,
    errors: &mut Vec<TemplateDiagnostic>,
    warnings: &mut Vec<TemplateDiagnostic>,
    seen_msgs: &mut HashSet<String>,
) {
    for mut d in r_errs {
        let key = format!("{}|{}", target, d.message);
        if seen_msgs.insert(key) {
            d.message = format!("（{} 渲染结果）{}", sample_label, d.message);
            errors.push(d);
        }
    }
    for w in r_warns {
        if seen_msgs.insert(format!("warn|{}|{}", target, w.message)) {
            warnings.push(w);
        }
    }
}

pub fn validate_telegram_template_draft(
    event: &str,
    preset: &str,
    standard_template: &str,
    rich_html: &str,
) -> TelegramTemplateValidationResult {
    let eff_event = match event.trim() {
        "realtime_strm" | "sync_task" | "emby_event" | "circuit_breaker" => event.trim(),
        _ => "realtime_strm",
    };
    let eff_preset = if preset.trim().is_empty() {
        "compact"
    } else {
        preset.trim()
    };
    let effective_std = if standard_template.trim().is_empty() {
        preset_template_for(eff_preset, eff_event)
    } else {
        standard_template
    };
    let effective_rich = if rich_html.trim().is_empty() {
        rich_html_preset_template_for(eff_preset, eff_event)
    } else {
        rich_html
    };

    let mut standard_errors = validate_template_syntax(effective_std, "standard");
    let std_max = if eff_event == "emby_event" {
        TELEGRAM_EMBY_CAPTION_MAX_CHARS
    } else {
        TELEGRAM_STANDARD_HTML_MAX_CHARS
    };
    let mut warnings = Vec::new();
    let std_oversized = effective_std.chars().count()
        > crate::integrations::telegram_rich_validator::TELEGRAM_TEMPLATE_MAX_CHARS;
    if !std_oversized {
        let (std_html_errs, std_warns) =
            validate_telegram_standard_html(effective_std, true, false, std_max);
        standard_errors.extend(std_html_errs);
        warnings.extend(std_warns);
    }

    let mut rich_errors = validate_template_syntax(effective_rich, "rich");
    let rich_oversized = effective_rich.chars().count()
        > crate::integrations::telegram_rich_validator::TELEGRAM_TEMPLATE_MAX_CHARS;
    if !rich_oversized {
        let (rich_html_errs, rich_warns) = validate_telegram_rich_html(effective_rich, true, false);
        rich_errors.extend(rich_html_errs);
        warnings.extend(rich_warns);
    }

    if std_oversized || rich_oversized {
        return TelegramTemplateValidationResult {
            valid: false,
            standard_errors,
            rich_errors,
            warnings,
            previews: Vec::new(),
        };
    }

    let samples = build_telegram_studio_samples(eff_event);
    let mut tg_draft = TelegramChannelConfig {
        template_preset: eff_preset.to_string(),
        ..Default::default()
    };
    if !standard_template.trim().is_empty() {
        tg_draft
            .custom_templates
            .insert(eff_event.to_string(), standard_template.to_string());
    }
    if !rich_html.trim().is_empty() {
        tg_draft
            .custom_rich_templates
            .insert(eff_event.to_string(), rich_html.to_string());
    }

    let mut previews: Vec<TelegramStudioScenarioPreview> = Vec::with_capacity(samples.len());
    let mut seen_msgs: HashSet<String> = standard_errors
        .iter()
        .chain(rich_errors.iter())
        .map(|d| format!("{}|{}", d.target, d.message))
        .collect();

    for sample in &samples {
        let (std_out, rich_out, has_poster, has_buttons) =
            render_sample_outputs(eff_event, &tg_draft, sample);

        if standard_errors.is_empty() {
            let (r_errs, r_warns) = validate_telegram_standard_html(&std_out, false, true, std_max);
            append_rendered_diagnostics(
                "standard",
                sample.label,
                r_errs,
                r_warns,
                &mut standard_errors,
                &mut warnings,
                &mut seen_msgs,
            );
        }
        if rich_errors.is_empty() {
            let (r_errs, r_warns) = validate_telegram_rich_html(&rich_out, false, true);
            append_rendered_diagnostics(
                "rich",
                sample.label,
                r_errs,
                r_warns,
                &mut rich_errors,
                &mut warnings,
                &mut seen_msgs,
            );
        }

        previews.push(TelegramStudioScenarioPreview {
            scenario: sample.scenario.to_string(),
            label: sample.label.to_string(),
            standard_html: std_out,
            rich_html: rich_out,
            has_poster,
            has_buttons,
        });
    }

    TelegramTemplateValidationResult {
        valid: standard_errors.is_empty() && rich_errors.is_empty(),
        standard_errors,
        rich_errors,
        warnings,
        previews,
    }
}
