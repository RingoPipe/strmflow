use super::parser::parse_media_fields;
use super::validate::{normalize_override_value, parse_season_override, sanitize_filename_chars};
use crate::filemanager::types::{FmBatchRenameRule, FmRenameTemplateToken};
use std::collections::HashMap;

fn format_episode_number(det_ep: Option<i32>, ep_offset: i32, pad: usize) -> String {
    det_ep
        .map(|e| {
            format!(
                "{:0width$}",
                e.saturating_add(ep_offset).max(0),
                width = pad
            )
        })
        .unwrap_or_default()
}

fn format_season_episode(
    season_num: Option<u32>,
    det_ep: Option<i32>,
    ep_offset: i32,
    pad: usize,
) -> String {
    match (season_num, det_ep) {
        (Some(s), Some(e)) => format!(
            "S{:02}E{:0width$}",
            s,
            e.saturating_add(ep_offset).max(0),
            width = pad
        ),
        (None, Some(e)) => format!(
            "S01E{:0width$}",
            e.saturating_add(ep_offset).max(0),
            width = pad
        ),
        _ => String::new(),
    }
}

fn format_sequence_index(start_num: usize, idx: usize, step: usize, pad: usize) -> String {
    let seq_num = start_num.saturating_add(idx.saturating_mul(step.max(1)));
    format!("{:0width$}", seq_num, width = pad)
}

fn build_template_fields(
    stem: &str,
    ext: &str,
    idx: usize,
    rule: &FmBatchRenameRule,
) -> HashMap<&'static str, String> {
    let parsed = parse_media_fields(stem);
    let pad = rule.ep_pad.clamp(1, 6);
    let season_num = parse_season_override(&rule.field_overrides).or(parsed.detected_season);
    let season = season_num.map(|s| format!("{:02}", s)).unwrap_or_default();
    let episode = format_episode_number(parsed.detected_episode, rule.ep_offset, pad);
    let season_episode =
        format_season_episode(season_num, parsed.detected_episode, rule.ep_offset, pad);
    let index = format_sequence_index(rule.start_num, idx, rule.step, pad);

    HashMap::from([
        ("title", parsed.title),
        ("year", parsed.year),
        ("season", season),
        ("episode", episode),
        ("season_episode", season_episode),
        ("resolution", parsed.resolution),
        ("video_codec", parsed.video_codec),
        ("audio_codec", parsed.audio_codec),
        ("source", parsed.source),
        ("release_group", parsed.release_group),
        ("subtitle_tag", parsed.subtitle_tag),
        ("custom", String::new()),
        ("index", index),
        ("stem", stem.to_string()),
        ("ext", ext.to_string()),
    ])
}

fn resolve_token_value(
    token: &FmRenameTemplateToken,
    auto_fields: &HashMap<&'static str, String>,
    overrides: &HashMap<String, String>,
) -> String {
    let key = token.value.trim();
    if let Some(ov) = overrides.get(key) {
        if let Some(normalized) = normalize_override_value(key, ov) {
            return normalized;
        }
    }
    auto_fields.get(key).cloned().unwrap_or_default()
}

pub(in crate::filemanager::rename) fn apply_template_tokens_rule(
    stem: &str,
    ext: &str,
    idx: usize,
    rule: &FmBatchRenameRule,
) -> String {
    if rule.template_tokens.is_empty() {
        return format!("{}{}", stem, ext);
    }
    let auto_fields = build_template_fields(stem, ext, idx, rule);
    let mut out = String::new();
    for tok in &rule.template_tokens {
        if tok.kind == "text" {
            out.push_str(&tok.value);
            continue;
        }
        let val = resolve_token_value(tok, &auto_fields, &rule.field_overrides);
        if val.is_empty() {
            if !tok.optional {
                out.push_str(&tok.prefix);
                out.push_str(&tok.suffix);
            }
            continue;
        }
        out.push_str(&tok.prefix);
        out.push_str(&val);
        out.push_str(&tok.suffix);
    }
    sanitize_filename_chars(&out)
}
