use crate::models::CloudNode;
use anyhow::{anyhow, Result};
use std::collections::HashMap;

pub(in crate::filemanager::transfer) fn partition_ready_folder_level(
    remaining_dirs: Vec<CloudNode>,
    id_map: &HashMap<String, String>,
) -> (Vec<(CloudNode, String)>, Vec<CloudNode>) {
    let mut ready = Vec::new();
    let mut next_round = Vec::new();
    for d in remaining_dirs {
        if let Some(mapped_parent) = id_map.get(&d.parent_id).cloned() {
            ready.push((d, mapped_parent));
        } else {
            next_round.push(d);
        }
    }
    (ready, next_round)
}

pub(in crate::filemanager::transfer) fn build_folder_file_jobs(
    files: Vec<CloudNode>,
    id_map: &HashMap<String, String>,
) -> Result<Vec<(CloudNode, String)>> {
    let mut file_jobs = Vec::with_capacity(files.len());
    for f in files {
        let Some(mapped_parent) = id_map.get(&f.parent_id).cloned() else {
            return Err(anyhow!(
                "文件 '{}' ({}) 的父目录 ({}) 缺少目标目录映射，已中止复制",
                f.name,
                f.id,
                f.parent_id
            ));
        };
        file_jobs.push((f, mapped_parent));
    }
    Ok(file_jobs)
}
