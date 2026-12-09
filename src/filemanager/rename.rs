use super::security::{
    collect_allowed_local_roots, is_protected_system_path,
    resolve_allowed_existing_path_with_roots, resolve_allowed_target_path_with_roots,
    validate_single_name, ACCESS_DENIED_PREFIX,
};
use super::types::{
    FmBatchRenameExecuteReq, FmBatchRenameItemInput, FmBatchRenamePreviewReq,
    FmBatchRenamePreviewRow, FmBatchRenameRule, FmOpResult, FmRenameReq,
};
use super::{notify_rclone_paths, resolve_drive_writable_pool_or_err};
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::strm::file_ext_lower;
use anyhow::{anyhow, bail, Result};
use regex::{Regex, RegexBuilder};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Semaphore;

pub(super) const VIDEO_EXTS: &[&str] = &[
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

fn parse_episode_parts(stem: &str) -> (String, Option<u32>, Option<i32>, String) {
    // 1. Standard S01E05 or S1E05
    if let Ok(re) = Regex::new(r"(?i)^(.*?)[.\s_-]*S(\d{1,2})E(\d{1,4})(.*)$") {
        if let Some(c) = re.captures(stem) {
            let title = c[1].trim_matches(['.', ' ', '-', '_']).to_string();
            let s = c[2].parse::<u32>().ok();
            let e = c[3].parse::<i32>().ok();
            let tail = c[4].trim().to_string();
            return (title, s, e, tail);
        }
    }
    // 2. Chinese 第01集 / 第01话 / 第01話
    if let Ok(re) = Regex::new(r"^(.*?)[.\s_-]*第\s*(\d{1,4})\s*[集话話回](.*)$") {
        if let Some(c) = re.captures(stem) {
            let title = c[1].trim_matches(['.', ' ', '-', '_']).to_string();
            let e = c[2].parse::<i32>().ok();
            let tail = c[3].trim().to_string();
            return (title, None, e, tail);
        }
    }
    // 3. E05 / EP05 / [05] / - 05
    if let Ok(re) = Regex::new(
        r"(?i)^(.*?)(?:[.\s_-]+EP?(\d{1,4})|\s*\[\s*(\d{1,4})\s*\]|\s+-\s+(\d{1,4}))(.*)$",
    ) {
        if let Some(c) = re.captures(stem) {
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
    }
    (stem.to_string(), None, None, String::new())
}

pub fn compute_batch_rename_preview(
    items: &[FmBatchRenameItemInput],
    rule: &FmBatchRenameRule,
    existing_sibling_names: &HashMap<String, HashSet<String>>,
) -> Result<Vec<FmBatchRenamePreviewRow>> {
    let compiled_re = if rule.mode == "replace" && rule.use_regex && !rule.find.is_empty() {
        Some(
            RegexBuilder::new(&rule.find)
                .case_insensitive(!rule.case_sensitive)
                .build()
                .map_err(|e| anyhow!("正则表达式语法错误: {}", e))?,
        )
    } else {
        None
    };

    let mut rows: Vec<FmBatchRenamePreviewRow> = Vec::with_capacity(items.len());
    let mut target_counts: HashMap<(String, String), usize> = HashMap::new();
    let batch_old_names_by_parent: HashMap<String, HashSet<String>> = {
        let mut m: HashMap<String, HashSet<String>> = HashMap::new();
        for it in items {
            m.entry(it.parent_id.clone())
                .or_default()
                .insert(it.name.clone());
        }
        m
    };

    for (idx, item) in items.iter().enumerate() {
        let (stem, ext) = split_stem_ext(&item.name, item.is_dir);
        let new_name = match rule.mode.as_str() {
            "replace" => {
                let subject = if rule.include_ext || item.is_dir {
                    item.name.clone()
                } else {
                    stem.clone()
                };
                let replaced = if rule.find.is_empty() {
                    subject
                } else if let Some(ref re) = compiled_re {
                    re.replace_all(&subject, rule.replace.as_str()).to_string()
                } else if rule.case_sensitive {
                    subject.replace(&rule.find, &rule.replace)
                } else {
                    let esc = regex::escape(&rule.find);
                    RegexBuilder::new(&esc)
                        .case_insensitive(true)
                        .build()
                        .map(|re| re.replace_all(&subject, rule.replace.as_str()).to_string())
                        .unwrap_or(subject)
                };
                if rule.include_ext || item.is_dir {
                    replaced
                } else {
                    format!("{}{}", replaced, ext)
                }
            }
            "affix" => {
                let chars: Vec<char> = stem.chars().collect();
                let start = rule.trim_start.min(chars.len());
                let end = chars.len().saturating_sub(rule.trim_end).max(start);
                let core: String = chars[start..end].iter().collect();
                format!("{}{}{}{}", rule.prefix, core, rule.suffix, ext)
            }
            "episode" => {
                let (det_title, det_season, det_ep, tail) = parse_episode_parts(&stem);
                let season = rule.season.or(det_season).unwrap_or(1);
                let ep_raw = det_ep.unwrap_or((idx as i32) + 1) + rule.ep_offset;
                let ep = ep_raw.max(0) as usize;
                let pad = rule.ep_pad.clamp(1, 6);
                let title = if !rule.title.trim().is_empty() {
                    rule.title.trim().to_string()
                } else if !det_title.is_empty() {
                    det_title
                } else {
                    stem.clone()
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
                    .replace("{ext}", &ext)
            }
            "sequence" => {
                let num = rule.start_num + idx * rule.step.max(1);
                let pad = rule.ep_pad.clamp(1, 6);
                let num_s = format!("{:0width$}", num, width = pad);
                let title = if !rule.title.trim().is_empty() {
                    rule.title.trim().to_string()
                } else {
                    stem.clone()
                };
                let tpl = if rule.template.trim().is_empty() {
                    "{title} {num}{ext}"
                } else {
                    rule.template.as_str()
                };
                tpl.replace("{title}", &title)
                    .replace("{num}", &num_s)
                    .replace("{ext}", &ext)
            }
            _ => item.name.clone(),
        };

        let new_name = new_name.trim().to_string();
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

    // Conflict detection pass
    for (idx, row) in rows.iter_mut().enumerate() {
        let parent_id = &items[idx].parent_id;
        if validate_single_name(&row.new_name).is_err() {
            row.conflict = Some("目标文件名不合法".into());
            continue;
        }
        if target_counts
            .get(&(parent_id.clone(), row.new_name.clone()))
            .copied()
            .unwrap_or(0)
            > 1
        {
            row.conflict = Some("批量重命名结果存在重名冲突".into());
            continue;
        }
        if row.changed {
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

    Ok(rows)
}

pub async fn rename_item(coord: &SyncCoordinator, req: &FmRenameReq) -> Result<()> {
    let new_name = validate_single_name(&req.new_name)?;
    if req.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let item_id = req.item_id.clone();
        return tokio::task::spawn_blocking(move || -> Result<()> {
            let src =
                resolve_allowed_existing_path_with_roots(&coord_c, item_id.trim(), &allowed_roots)?;
            if is_protected_system_path(&src) {
                bail!("{}禁止重命名受保护的系统路径", ACCESS_DENIED_PREFIX);
            }
            let parent = src.parent().ok_or_else(|| anyhow!("无法获取父目录"))?;
            let raw_dst = parent.join(&new_name);
            let dst = resolve_allowed_target_path_with_roots(
                &coord_c,
                &raw_dst.to_string_lossy(),
                &allowed_roots,
            )?;
            if dst == src {
                return Ok(());
            }
            if std::fs::symlink_metadata(&dst).is_ok() {
                bail!("目标名称 '{}' 已存在", new_name);
            }
            std::fs::rename(&src, &dst)?;
            Ok(())
        })
        .await
        .map_err(|e| anyhow!("本地重命名任务异常: {}", e))?;
    }

    let drive_id_q = req.drive_id.trim().to_string();
    let item_id_q = req.item_id.trim().to_string();
    let (drive, acc, is_dir, old_path) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let node = db.get_node(&item_id_q)?;
            let is_dir = node.as_ref().map(|n| n.is_dir).unwrap_or(false);
            let old_path = db.resolve_node_path(&item_id_q).ok().flatten();
            Ok((drive, acc, is_dir, old_path))
        })
        .await?;
    let (write_accts, _, _, _) =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, true, "重命名云端文件").await?;
    let write_acc = &write_accts[0];

    coord
        .gdrive
        .rename_file(write_acc, req.item_id.trim(), &new_name)
        .await?;
    let item_id_w = req.item_id.trim().to_string();
    let new_name_w = new_name.clone();
    let new_path = coord
        .db
        .run_blocking_write(move |db| {
            db.update_node_name(&item_id_w, &new_name_w)?;
            Ok(db.resolve_node_path(&item_id_w).ok().flatten())
        })
        .await?;

    let mut hints = Vec::new();
    if let Some(op) = old_path {
        hints.push(RcloneRefreshHint {
            path: op,
            is_dir,
            is_deleted: true,
        });
    }
    if let Some(np) = new_path {
        hints.push(RcloneRefreshHint {
            path: np,
            is_dir,
            is_deleted: false,
        });
    }
    notify_rclone_paths(coord, hints).await;
    Ok(())
}

pub async fn preview_batch_rename(
    coord: &SyncCoordinator,
    req: &FmBatchRenamePreviewReq,
) -> Result<Vec<FmBatchRenamePreviewRow>> {
    let mut parent_ids: HashSet<String> = HashSet::new();
    for it in &req.items {
        parent_ids.insert(it.parent_id.clone());
    }

    let siblings_by_parent: HashMap<String, HashSet<String>> = if req.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let items_c = req.items.clone();
        tokio::task::spawn_blocking(move || -> Result<_> {
            let mut map: HashMap<String, HashSet<String>> = HashMap::new();
            for it in &items_c {
                if !it.id.trim().is_empty() {
                    let _ = resolve_allowed_existing_path_with_roots(
                        &coord_c,
                        it.id.trim(),
                        &allowed_roots,
                    )?;
                }
            }
            for pid in parent_ids {
                let p = resolve_allowed_existing_path_with_roots(&coord_c, &pid, &allowed_roots)?;
                let mut set = HashSet::new();
                if let Ok(rd) = std::fs::read_dir(&p) {
                    for ent in rd.flatten() {
                        set.insert(ent.file_name().to_string_lossy().to_string());
                    }
                }
                map.insert(pid, set);
            }
            Ok(map)
        })
        .await
        .map_err(|e| anyhow!("批量重命名预览任务异常: {}", e))??
    } else {
        let drive_id_q = req.drive_id.trim().to_string();
        coord
            .db
            .run_blocking(move |db| {
                let mut map: HashMap<String, HashSet<String>> = HashMap::new();
                for pid in parent_ids {
                    let mut set = HashSet::new();
                    if let Ok(children) = db.browse_children(&drive_id_q, &pid) {
                        for ch in children {
                            set.insert(ch.name);
                        }
                    }
                    map.insert(pid, set);
                }
                Ok(map)
            })
            .await?
    };

    compute_batch_rename_preview(&req.items, &req.rule, &siblings_by_parent)
}

pub async fn execute_batch_rename(
    coord: &SyncCoordinator,
    req: &FmBatchRenameExecuteReq,
) -> Result<FmOpResult> {
    let mut out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    let active: Vec<&FmBatchRenamePreviewRow> = req
        .items
        .iter()
        .filter(|r| r.changed && r.conflict.is_none())
        .collect();
    if active.is_empty() {
        return Ok(out);
    }

    if req.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let all_items = req.items.clone();
        return tokio::task::spawn_blocking(move || -> Result<FmOpResult> {
            let active_owned: Vec<&FmBatchRenamePreviewRow> = all_items
                .iter()
                .filter(|r| r.changed && r.conflict.is_none())
                .collect();
            // Validate every item upfront before performing any filesystem mutation
            let mut validated: Vec<(PathBuf, PathBuf, PathBuf, String, String)> = Vec::new();
            for row in &all_items {
                let _ =
                    resolve_allowed_existing_path_with_roots(&coord_c, &row.id, &allowed_roots)?;
            }
            for row in &active_owned {
                let src =
                    resolve_allowed_existing_path_with_roots(&coord_c, &row.id, &allowed_roots)?;
                if is_protected_system_path(&src) {
                    bail!(
                        "{}禁止重命名受保护的系统路径 '{}'",
                        ACCESS_DENIED_PREFIX,
                        row.old_name
                    );
                }
                let parent = src.parent().ok_or_else(|| anyhow!("无法获取父目录"))?;
                let clean_new = validate_single_name(&row.new_name)?;
                let final_dst = resolve_allowed_target_path_with_roots(
                    &coord_c,
                    &parent.join(&clean_new).to_string_lossy(),
                    &allowed_roots,
                )?;
                let tmp = resolve_allowed_target_path_with_roots(
                    &coord_c,
                    &parent
                        .join(format!(
                            ".__sf_tmp_{}_{}",
                            uuid::Uuid::new_v4().simple(),
                            clean_new
                        ))
                        .to_string_lossy(),
                    &allowed_roots,
                )?;
                validated.push((src, tmp, final_dst, row.old_name.clone(), clean_new));
            }
            // Two-phase temp rename to safely handle cyclic shifts like E01 -> E02, E02 -> E03
            let mut staged: Vec<(PathBuf, PathBuf, PathBuf, String, String)> = Vec::new();
            for (src, tmp, final_dst, old_name, clean_new) in validated {
                match std::fs::rename(&src, &tmp) {
                    Ok(_) => staged.push((src, tmp, final_dst, old_name, clean_new)),
                    Err(e) => {
                        out.failed += 1;
                        out.errors
                            .push(format!("{} -> {}: {}", old_name, clean_new, e));
                    }
                }
            }
            for (src, tmp, final_dst, old_n, new_n) in staged {
                if std::fs::symlink_metadata(&final_dst).is_ok() {
                    out.failed += 1;
                    if std::fs::symlink_metadata(&src).is_err() {
                        if let Err(rb_err) = std::fs::rename(&tmp, &src) {
                            out.errors.push(format!(
                                "目标已存在，跳过 '{}'（回滚失败: {}）",
                                new_n, rb_err
                            ));
                        } else {
                            out.errors.push(format!("目标已存在，已回滚 '{}'", old_n));
                        }
                    } else {
                        out.errors.push(format!("目标已存在，跳过 '{}'", new_n));
                    }
                    continue;
                }
                match std::fs::rename(&tmp, &final_dst) {
                    Ok(_) => {
                        out.succeeded += 1;
                        out.messages.push(format!("{} -> {}", old_n, new_n));
                    }
                    Err(e) => {
                        out.failed += 1;
                        if std::fs::symlink_metadata(&src).is_err() {
                            if let Err(rb_err) = std::fs::rename(&tmp, &src) {
                                out.errors.push(format!(
                                    "{} -> {}: {}（回滚失败: {}）",
                                    old_n, new_n, e, rb_err
                                ));
                            } else {
                                out.errors.push(format!(
                                    "{} -> {}: {}（已回滚至 '{}'）",
                                    old_n, new_n, e, old_n
                                ));
                            }
                        } else {
                            out.errors.push(format!("{} -> {}: {}", old_n, new_n, e));
                        }
                    }
                }
            }
            Ok(out)
        })
        .await
        .map_err(|e| anyhow!("本地批量重命名任务异常: {}", e))?;
    }

    let drive_id_q = req.drive_id.trim().to_string();
    let (drive, acc) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            Ok((drive, acc))
        })
        .await?;
    let (write_pool, _, _, _) =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, true, "批量重命名云端文件").await?;
    let streams =
        crate::gdrive::auto_cloud_write_streams(write_pool.len(), 0).min(active.len().max(1));
    let sem = Arc::new(Semaphore::new(streams));
    let write_pool = Arc::new(write_pool);

    let mut valid_rows = Vec::new();
    for (idx, row) in active.iter().enumerate() {
        let Ok(clean_new) = validate_single_name(&row.new_name) else {
            out.failed += 1;
            out.errors.push(format!("非法文件名 '{}'", row.new_name));
            continue;
        };
        valid_rows.push((idx, row.id.clone(), row.old_name.clone(), clean_new));
    }
    let prepared = coord
        .db
        .run_blocking(move |db| {
            let mut prepared = Vec::with_capacity(valid_rows.len());
            for (idx, id, old_name, clean_new) in valid_rows {
                let is_dir = db
                    .get_node(&id)
                    .ok()
                    .flatten()
                    .map(|n| n.is_dir)
                    .unwrap_or(false);
                let old_p = db.resolve_node_path(&id).ok().flatten();
                prepared.push((idx, id, old_name, clean_new, is_dir, old_p));
            }
            Ok(prepared)
        })
        .await?;

    let mut handles = Vec::with_capacity(prepared.len());
    for (idx, id, old_name, clean_new, is_dir, old_p) in prepared {
        let permit = sem.clone().acquire_owned().await?;
        let gdrive = coord.gdrive.clone();
        let db = coord.db.clone();
        let w_acc = write_pool[idx % write_pool.len()].clone();
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            match gdrive.rename_file(&w_acc, &id, &clean_new).await {
                Ok(_) => {
                    let id_w = id.clone();
                    let name_w = clean_new.clone();
                    let new_p = db
                        .run_blocking_write(move |db| {
                            let _ = db.update_node_name(&id_w, &name_w);
                            Ok(db.resolve_node_path(&id_w).ok().flatten())
                        })
                        .await
                        .ok()
                        .flatten();
                    Ok((old_name, clean_new, is_dir, old_p, new_p))
                }
                Err(e) => Err(format!("{} -> {}: {}", old_name, clean_new, e)),
            }
        }));
    }

    let mut hints = Vec::new();
    for h in handles {
        match h.await {
            Ok(Ok((old_name, clean_new, is_dir, old_p, new_p))) => {
                if let Some(op) = old_p {
                    hints.push(RcloneRefreshHint {
                        path: op,
                        is_dir,
                        is_deleted: true,
                    });
                }
                if let Some(np) = new_p {
                    hints.push(RcloneRefreshHint {
                        path: np,
                        is_dir,
                        is_deleted: false,
                    });
                }
                out.succeeded += 1;
                out.messages.push(format!("{} -> {}", old_name, clean_new));
            }
            Ok(Err(e)) => {
                out.failed += 1;
                out.errors.push(e);
            }
            Err(e) => {
                out.failed += 1;
                out.errors.push(format!("重命名任务异常: {}", e));
            }
        }
    }
    notify_rclone_paths(coord, hints).await;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;
    use crate::db::Database;
    use crate::models::*;

    #[test]
    fn test_smart_batch_rename_episode_regex_and_conflict_detection() {
        let items = vec![
            FmBatchRenameItemInput {
                id: "1".into(),
                name: "[LoliHouse] 葬送的芙莉莲 - 01 [1080p].mkv".into(),
                is_dir: false,
                parent_id: "p1".into(),
            },
            FmBatchRenameItemInput {
                id: "2".into(),
                name: "[LoliHouse] 葬送的芙莉莲 - 02 [1080p].mkv".into(),
                is_dir: false,
                parent_id: "p1".into(),
            },
        ];
        let mut siblings = HashMap::new();
        siblings.insert(
            "p1".to_string(),
            items.iter().map(|i| i.name.clone()).collect(),
        );

        // 1. Episode template formatting with season & offset
        let rule_ep = FmBatchRenameRule {
            mode: "episode".into(),
            find: String::new(),
            replace: String::new(),
            use_regex: false,
            case_sensitive: false,
            include_ext: false,
            prefix: String::new(),
            suffix: String::new(),
            trim_start: 0,
            trim_end: 0,
            title: "葬送的芙莉莲".into(),
            season: Some(1),
            ep_offset: 0,
            ep_pad: 2,
            keep_tags: true,
            start_num: 1,
            step: 1,
            template: "{title} S{season}E{ep}{tags}{ext}".into(),
        };
        let rows = compute_batch_rename_preview(&items, &rule_ep, &siblings).unwrap();
        assert_eq!(rows[0].new_name, "葬送的芙莉莲 S01E01 [1080p].mkv");
        assert_eq!(rows[1].new_name, "葬送的芙莉莲 S01E02 [1080p].mkv");
        assert!(rows.iter().all(|r| r.conflict.is_none() && r.changed));

        // 2. Duplicate target collision must be flagged
        let rule_dup = FmBatchRenameRule {
            mode: "sequence".into(),
            template: "SameName{ext}".into(),
            ..rule_ep.clone()
        };
        let dup_rows = compute_batch_rename_preview(&items, &rule_dup, &siblings).unwrap();
        assert!(dup_rows.iter().all(|r| r.conflict.is_some()));

        // 3. Regex find & replace
        let rule_re = FmBatchRenameRule {
            mode: "replace".into(),
            find: r"^\[LoliHouse\]\s*".into(),
            replace: "".into(),
            use_regex: true,
            ..rule_ep
        };
        let re_rows = compute_batch_rename_preview(&items, &rule_re, &siblings).unwrap();
        assert_eq!(re_rows[0].new_name, "葬送的芙莉莲 - 01 [1080p].mkv");
    }

    #[tokio::test]
    async fn test_local_batch_rename_rolls_back_temp_files_on_phase_two_collision() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let root = tmp.path().join("media");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&root).unwrap();

        let src_a = root.join("a.mkv");
        let existing_b = root.join("b.mkv");
        std::fs::write(&src_a, "FILE_A").unwrap();
        std::fs::write(&existing_b, "FILE_B").unwrap();

        let db = Database::open(&data_dir.join("rollback.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-media".into(),
            name: "Media".into(),
            path: root.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.unwrap();
        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);

        // Phase 1 renames a.mkv -> .__sf_tmp_*, phase 2 collides with existing b.mkv and must roll back
        let res = execute_batch_rename(
            &coord,
            &FmBatchRenameExecuteReq {
                medium: "local".into(),
                drive_id: String::new(),
                items: vec![FmBatchRenamePreviewRow {
                    id: src_a.to_string_lossy().to_string(),
                    old_name: "a.mkv".into(),
                    new_name: "b.mkv".into(),
                    changed: true,
                    conflict: None,
                }],
            },
        )
        .await
        .unwrap();

        assert_eq!(res.succeeded, 0);
        assert_eq!(res.failed, 1);
        assert!(
            src_a.exists(),
            "a.mkv must be rolled back to its original path"
        );
        assert_eq!(std::fs::read_to_string(&src_a).unwrap(), "FILE_A");
        assert_eq!(std::fs::read_to_string(&existing_b).unwrap(), "FILE_B");

        let leftover_tmps: Vec<String> = std::fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.starts_with(".__sf_tmp_"))
            .collect();
        assert!(
            leftover_tmps.is_empty(),
            "no .__sf_tmp_* temp files may remain after rollback, found: {:?}",
            leftover_tmps
        );
    }
}
