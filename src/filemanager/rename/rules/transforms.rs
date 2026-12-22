use super::episode::parse_episode_parts;
use super::media::split_stem_ext;
use crate::filemanager::rename::template::apply_template_tokens_rule;
use crate::filemanager::types::{FmBatchRenameItemInput, FmBatchRenameRule};
use anyhow::{anyhow, Result};
use regex::{Regex, RegexBuilder};

pub(super) fn compile_replace_regex(rule: &FmBatchRenameRule) -> Result<Option<Regex>> {
    if rule.mode != "replace" || rule.find.is_empty() {
        return Ok(None);
    }
    if rule.use_regex {
        return RegexBuilder::new(&rule.find)
            .case_insensitive(!rule.case_sensitive)
            .build()
            .map(Some)
            .map_err(|e| anyhow!("正则表达式语法错误: {}", e));
    }
    if !rule.case_sensitive {
        let esc = regex::escape(&rule.find);
        return RegexBuilder::new(&esc)
            .case_insensitive(true)
            .build()
            .map(Some)
            .map_err(|e| anyhow!("正则表达式语法错误: {}", e));
    }
    Ok(None)
}

fn apply_replace_rule(
    item: &FmBatchRenameItemInput,
    stem: &str,
    ext: &str,
    rule: &FmBatchRenameRule,
    compiled_re: Option<&Regex>,
) -> String {
    let subject = if rule.include_ext || item.is_dir {
        item.name.clone()
    } else {
        stem.to_string()
    };
    let replaced = if rule.find.is_empty() {
        subject
    } else if let Some(re) = compiled_re {
        re.replace_all(&subject, rule.replace.as_str()).to_string()
    } else {
        subject.replace(&rule.find, &rule.replace)
    };
    if rule.include_ext || item.is_dir {
        replaced
    } else {
        format!("{}{}", replaced, ext)
    }
}

fn apply_affix_rule(stem: &str, ext: &str, rule: &FmBatchRenameRule) -> String {
    let chars: Vec<char> = stem.chars().collect();
    let start = rule.trim_start.min(chars.len());
    let end = chars.len().saturating_sub(rule.trim_end).max(start);
    let core: String = chars[start..end].iter().collect();
    format!("{}{}{}{}", rule.prefix, core, rule.suffix, ext)
}

pub(super) fn apply_episode_rule(
    stem: &str,
    ext: &str,
    idx: usize,
    rule: &FmBatchRenameRule,
) -> String {
    let (det_title, det_season, det_ep, tail) = parse_episode_parts(stem);
    let season = rule.season.or(det_season).unwrap_or(1);
    let fallback_ep = i32::try_from(idx).unwrap_or(i32::MAX).saturating_add(1);
    let ep_raw = det_ep.unwrap_or(fallback_ep).saturating_add(rule.ep_offset);
    let ep = ep_raw.max(0) as usize;
    let pad = rule.ep_pad.clamp(1, 6);
    let title = if !rule.title.trim().is_empty() {
        rule.title.trim().to_string()
    } else if !det_title.is_empty() {
        det_title
    } else {
        stem.to_string()
    };
    let tags = if rule.keep_tags && !tail.is_empty() {
        if tail.starts_with('.') || tail.starts_with(' ') {
            tail
        } else {
            format!(" {}", tail)
        }
    } else {
        String::new()
    };
    let season_s = format!("{:02}", season);
    let ep_s = format!("{:0width$}", ep, width = pad);
    let tpl = if rule.template.trim().is_empty() {
        "{title} S{season}E{ep}{tags}{ext}"
    } else {
        rule.template.as_str()
    };
    tpl.replace("{title}", &title)
        .replace("{season}", &season_s)
        .replace("{ep}", &ep_s)
        .replace("{tags}", &tags)
        .replace("{ext}", ext)
}

pub(super) fn apply_sequence_rule(
    stem: &str,
    ext: &str,
    idx: usize,
    rule: &FmBatchRenameRule,
) -> String {
    let num = rule
        .start_num
        .saturating_add(idx.saturating_mul(rule.step.max(1)));
    let pad = rule.ep_pad.clamp(1, 6);
    let num_s = format!("{:0width$}", num, width = pad);
    let title = if !rule.title.trim().is_empty() {
        rule.title.trim().to_string()
    } else {
        stem.to_string()
    };
    let tpl = if rule.template.trim().is_empty() {
        "{title} {num}{ext}"
    } else {
        rule.template.as_str()
    };
    tpl.replace("{title}", &title)
        .replace("{num}", &num_s)
        .replace("{ext}", ext)
}

pub(super) fn compute_single_new_name(
    item: &FmBatchRenameItemInput,
    idx: usize,
    rule: &FmBatchRenameRule,
    compiled_re: Option<&Regex>,
) -> String {
    let (stem, ext) = split_stem_ext(&item.name, item.is_dir);
    let raw = match rule.mode.as_str() {
        "template" => apply_template_tokens_rule(&stem, &ext, idx, rule),
        "replace" => apply_replace_rule(item, &stem, &ext, rule, compiled_re),
        "affix" => apply_affix_rule(&stem, &ext, rule),
        "episode" => apply_episode_rule(&stem, &ext, idx, rule),
        "sequence" => apply_sequence_rule(&stem, &ext, idx, rule),
        _ => item.name.clone(),
    };
    raw.trim().to_string()
}
