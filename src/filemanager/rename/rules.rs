use super::super::security::validate_single_name;
use super::super::types::{FmBatchRenameItemInput, FmBatchRenamePreviewRow, FmBatchRenameRule};
use crate::strm::file_ext_lower;
use anyhow::{anyhow, Result};
use regex::{Regex, RegexBuilder};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

pub(in crate::filemanager) const VIDEO_EXTS: &[&str] = &[
    ".mkv", ".mp4", ".avi", ".ts", ".m2ts", ".iso", ".mov", ".wmv", ".flv", ".rmvb", ".webm",
];
const SUB_EXTS: &[&str] = &[".ass", ".srt", ".ssa", ".sup", ".sub", ".vtt"];
const IMG_EXTS: &[&str] = &[".jpg", ".jpeg", ".png", ".webp", ".tbn", ".svg", ".gif"];
const TEXT_EXTS: &[&str] = &[
    ".strm", ".nfo", ".xml", ".json", ".txt", ".ass", ".srt", ".ssa", ".vtt", ".log", ".ini",
    ".conf", ".yaml", ".yml", ".md",
];

pub fn classify_media_kind(name: &str, is_dir: bool) -> (String, String) {
    if is_dir {
        return (String::new(), "dir".to_string());
    }
    let ext = file_ext_lower(name);
    let kind = if ext == ".strm" {
        "strm"
    } else if VIDEO_EXTS.contains(&ext.as_str()) {
        "video"
    } else if SUB_EXTS.contains(&ext.as_str()) {
        "subtitle"
    } else if IMG_EXTS.contains(&ext.as_str()) {
        "image"
    } else if TEXT_EXTS.contains(&ext.as_str()) {
        "text"
    } else {
        "other"
    };
    (ext, kind.to_string())
}

fn split_stem_ext(name: &str, is_dir: bool) -> (String, String) {
    if is_dir {
        return (name.to_string(), String::new());
    }
    if let Some(dot) = name.rfind('.') {
        if dot > 0 && dot + 1 < name.len() {
            return (name[..dot].to_string(), name[dot..].to_string());
        }
    }
    (name.to_string(), String::new())
}

fn episode_sxe_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(.*?)[.\s_-]*S(\d{1,2})E(\d{1,4})(.*)$")
            .expect("valid static SxxExx episode regex")
    })
}

fn episode_chinese_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(.*?)[.\s_-]*第\s*(\d{1,4})\s*[集话話回](.*)$")
            .expect("valid static Chinese episode regex")
    })
}

fn episode_generic_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)^(.*?)(?:[.\s_-]+EP?(\d{1,4})|\s*\[\s*(\d{1,4})\s*\]|\s+-\s+(\d{1,4}))(.*)$",
        )
        .expect("valid static generic episode regex")
    })
}

pub(super) fn parse_episode_parts(stem: &str) -> (String, Option<u32>, Option<i32>, String) {
    // Standard S01E05 or S1E05
    if let Some(c) = episode_sxe_regex().captures(stem) {
        let title = c[1].trim_matches(['.', ' ', '-', '_']).to_string();
        let s = c[2].parse::<u32>().ok();
        let e = c[3].parse::<i32>().ok();
        let tail = c[4].trim().to_string();
        return (title, s, e, tail);
    }
    // Chinese 第01集 / 第01话 / 第01話
    if let Some(c) = episode_chinese_regex().captures(stem) {
        let title = c[1].trim_matches(['.', ' ', '-', '_']).to_string();
        let e = c[2].parse::<i32>().ok();
        let tail = c[3].trim().to_string();
        return (title, None, e, tail);
    }
    // E05 / EP05 / [05] / - 05
    if let Some(c) = episode_generic_regex().captures(stem) {
        let title = c[1].trim_matches(['.', ' ', '-', '_']).to_string();
        let ep_s = c
            .get(2)
            .or_else(|| c.get(3))
            .or_else(|| c.get(4))
            .map(|m| m.as_str());
        let e = ep_s.and_then(|v| v.parse::<i32>().ok());
        let tail = c[5].trim().to_string();
        return (title, None, e, tail);
    }
    (stem.to_string(), None, None, String::new())
}

fn compile_replace_regex(rule: &FmBatchRenameRule) -> Result<Option<Regex>> {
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

fn apply_episode_rule(stem: &str, ext: &str, idx: usize, rule: &FmBatchRenameRule) -> String {
    let (det_title, det_season, det_ep, tail) = parse_episode_parts(stem);
    let season = rule.season.or(det_season).unwrap_or(1);
    let ep_raw = det_ep.unwrap_or((idx as i32) + 1) + rule.ep_offset;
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

fn apply_sequence_rule(stem: &str, ext: &str, idx: usize, rule: &FmBatchRenameRule) -> String {
    let num = rule.start_num + idx * rule.step.max(1);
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

fn compute_single_new_name(
    item: &FmBatchRenameItemInput,
    idx: usize,
    rule: &FmBatchRenameRule,
    compiled_re: Option<&Regex>,
) -> String {
    let (stem, ext) = split_stem_ext(&item.name, item.is_dir);
    let raw = match rule.mode.as_str() {
        "template" => super::template::apply_template_tokens_rule(&stem, &ext, idx, rule),
        "replace" => apply_replace_rule(item, &stem, &ext, rule, compiled_re),
        "affix" => apply_affix_rule(&stem, &ext, rule),
        "episode" => apply_episode_rule(&stem, &ext, idx, rule),
        "sequence" => apply_sequence_rule(&stem, &ext, idx, rule),
        _ => item.name.clone(),
    };
    raw.trim().to_string()
}

fn mark_rename_conflicts(
    items: &[FmBatchRenameItemInput],
    rows: &mut [FmBatchRenamePreviewRow],
    target_counts: &HashMap<(String, String), usize>,
    batch_old_names_by_parent: &HashMap<String, HashSet<String>>,
    existing_sibling_names: &HashMap<String, HashSet<String>>,
) {
    for (idx, row) in rows.iter_mut().enumerate() {
        let parent_id = &items[idx].parent_id;
        if validate_single_name(&row.new_name).is_err() {
            row.conflict = Some("目标文件名不合法".into());
            continue;
        }
        let count = target_counts
            .get(&(parent_id.clone(), row.new_name.clone()))
            .copied()
            .unwrap_or(0);
        if count > 1 {
            row.conflict = Some("批量重命名结果存在重名冲突".into());
            continue;
        }
        if !row.changed {
            continue;
        }
        let exists_on_parent = existing_sibling_names
            .get(parent_id)
            .map(|set| set.contains(&row.new_name))
            .unwrap_or(false);
        let is_part_of_batch = batch_old_names_by_parent
            .get(parent_id)
            .map(|set| set.contains(&row.new_name))
            .unwrap_or(false);
        if exists_on_parent && !is_part_of_batch {
            row.conflict = Some("同目录已存在同名文件".into());
        }
    }
}

pub fn compute_batch_rename_preview(
    items: &[FmBatchRenameItemInput],
    rule: &FmBatchRenameRule,
    existing_sibling_names: &HashMap<String, HashSet<String>>,
) -> Result<Vec<FmBatchRenamePreviewRow>> {
    let compiled_re = compile_replace_regex(rule)?;
    let mut rows: Vec<FmBatchRenamePreviewRow> = Vec::with_capacity(items.len());
    let mut target_counts: HashMap<(String, String), usize> = HashMap::new();
    let mut batch_old_names_by_parent: HashMap<String, HashSet<String>> = HashMap::new();
    for it in items {
        batch_old_names_by_parent
            .entry(it.parent_id.clone())
            .or_default()
            .insert(it.name.clone());
    }

    for (idx, item) in items.iter().enumerate() {
        let new_name = compute_single_new_name(item, idx, rule, compiled_re.as_ref());
        let changed = new_name != item.name;
        *target_counts
            .entry((item.parent_id.clone(), new_name.clone()))
            .or_insert(0) += 1;
        rows.push(FmBatchRenamePreviewRow {
            id: item.id.clone(),
            old_name: item.name.clone(),
            new_name,
            changed,
            conflict: None,
        });
    }

    mark_rename_conflicts(
        items,
        &mut rows,
        &target_counts,
        &batch_old_names_by_parent,
        existing_sibling_names,
    );
    Ok(rows)
}
