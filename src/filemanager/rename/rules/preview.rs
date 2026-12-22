use super::transforms::{compile_replace_regex, compute_single_new_name};
use crate::filemanager::security::validate_single_name;
use crate::filemanager::types::{
    FmBatchRenameItemInput, FmBatchRenamePreviewRow, FmBatchRenameRule,
};
use anyhow::Result;
use std::collections::{HashMap, HashSet};

pub(in crate::filemanager::rename) const LOCAL_MAX_FILENAME_BYTES: usize = 212;

fn mark_rename_conflicts(
    items: &[FmBatchRenameItemInput],
    rows: &mut [FmBatchRenamePreviewRow],
    target_counts: &HashMap<(String, String), usize>,
    batch_old_names_by_parent: &HashMap<String, HashSet<String>>,
    existing_sibling_names: &HashMap<String, HashSet<String>>,
    max_name_bytes: Option<usize>,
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
        if let Some(limit) = max_name_bytes {
            if row.new_name.len() > limit {
                row.conflict = Some(format!(
                    "目标文件名过长（{} 字节，本地存储上限 {} 字节）",
                    row.new_name.len(),
                    limit
                ));
                continue;
            }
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
    compute_batch_rename_preview_with_limit(items, rule, existing_sibling_names, None)
}

pub(in crate::filemanager::rename) fn compute_batch_rename_preview_with_limit(
    items: &[FmBatchRenameItemInput],
    rule: &FmBatchRenameRule,
    existing_sibling_names: &HashMap<String, HashSet<String>>,
    max_name_bytes: Option<usize>,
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
        max_name_bytes,
    );
    Ok(rows)
}
