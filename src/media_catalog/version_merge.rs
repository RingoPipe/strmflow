use super::types::{
    EpisodeCellState, MergeVersionsReq, MergeVersionsResp, MergeableVersionCluster,
    VersionProgressRow,
};
use crate::engine::SyncCoordinator;
use crate::filemanager::{rename_item, validate_single_name, FmRenameReq};
use crate::metadata::is_paired_to_stem;
use crate::models::{DownstreamChangeEvent, DriveRecord, SyncTask};
use crate::path_utils::{norm_slash_path, to_windows_io_path};
use anyhow::{anyhow, Result};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

fn is_connector_char(ch: char) -> bool {
    matches!(ch, '&' | '@' | '+' | '×' | '＆' | '、' | '/')
}

pub(super) fn normalize_joint_group_tokens(group: &str) -> Vec<String> {
    let mut tokens: Vec<String> = group
        .split(is_connector_char)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    tokens.sort();
    tokens.dedup();
    tokens
}

pub(super) fn detect_mergeable_clusters(
    season_number: u32,
    versions: &[VersionProgressRow],
) -> Vec<MergeableVersionCluster> {
    let mut buckets: BTreeMap<(String, Vec<String>), Vec<&VersionProgressRow>> = BTreeMap::new();
    for v in versions {
        let g = v.release_group.trim();
        if g.is_empty() || g == "未标注制作组" {
            continue;
        }
        let tokens = normalize_joint_group_tokens(g);
        if tokens.len() < 2 {
            continue;
        }
        buckets
            .entry((v.quality.trim().to_ascii_lowercase(), tokens))
            .or_default()
            .push(v);
    }

    let mut out = Vec::new();
    for ((quality_key, tokens), members) in buckets {
        let distinct_groups: BTreeSet<&str> =
            members.iter().map(|m| m.release_group.trim()).collect();
        if distinct_groups.len() < 2 {
            continue;
        }
        let mut seen_eps: HashSet<u32> = HashSet::new();
        let mut overlap = 0usize;
        let mut member_file_ids = Vec::new();
        for m in &members {
            for fid in &m.file_ids {
                if !fid.is_empty() && !member_file_ids.contains(fid) {
                    member_file_ids.push(fid.clone());
                }
            }
            for cell in &m.cells {
                if cell.state == EpisodeCellState::Present && !seen_eps.insert(cell.episode) {
                    overlap += 1;
                }
            }
        }
        let suggested = members
            .iter()
            .max_by(|a, b| {
                a.present_count
                    .cmp(&b.present_count)
                    .then_with(|| b.release_group.cmp(&a.release_group))
            })
            .map(|m| m.release_group.clone())
            .unwrap_or_default();

        out.push(MergeableVersionCluster {
            cluster_id: format!("s{}:{}:{}", season_number, quality_key, tokens.join("+")),
            season_number,
            quality: members
                .first()
                .map(|m| m.quality.clone())
                .unwrap_or_default(),
            member_version_keys: members.iter().map(|m| m.version_key.clone()).collect(),
            member_release_groups: members.iter().map(|m| m.release_group.clone()).collect(),
            member_file_ids,
            is_complementary: overlap == 0,
            combined_episode_count: seen_eps.len(),
            suggested_release_group: suggested,
        });
    }
    out
}

pub(super) fn replace_release_group_in_filename(
    filename: &str,
    source_groups: &[String],
    target_group: &str,
) -> Option<String> {
    let target = target_group.trim();
    if target.is_empty() || validate_single_name(target).is_err() {
        return None;
    }
    let path = Path::new(filename);
    let stem = path.file_stem()?.to_str()?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");

    let mut candidates: Vec<&str> = source_groups
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != target)
        .collect();
    candidates.sort_by_key(|a| std::cmp::Reverse(a.len()));
    candidates.dedup();

    let mut new_stem: Option<String> = None;
    for src in &candidates {
        if let Some(pos) = stem.find(src) {
            let mut s = String::with_capacity(stem.len() + target.len());
            s.push_str(&stem[..pos]);
            s.push_str(target);
            s.push_str(&stem[pos + src.len()..]);
            new_stem = Some(s);
            break;
        }
    }
    if new_stem.is_none() {
        let lower_stem = stem.to_ascii_lowercase();
        for src in &candidates {
            let lower_src = src.to_ascii_lowercase();
            if lower_stem.len() == stem.len() {
                if let Some(pos) = lower_stem.find(&lower_src) {
                    let mut s = String::with_capacity(stem.len() + target.len());
                    s.push_str(&stem[..pos]);
                    s.push_str(target);
                    s.push_str(&stem[pos + src.len()..]);
                    new_stem = Some(s);
                    break;
                }
            }
        }
    }

    let ns = new_stem?;
    let next_name = if ext.is_empty() {
        ns
    } else {
        format!("{}.{}", ns, ext)
    };
    if next_name == filename {
        return None;
    }
    validate_single_name(&next_name).ok()?;
    Some(next_name)
}

fn resolve_local_dir_for_cloud_file(
    drive: &DriveRecord,
    task: &SyncTask,
    cloud_file_path: &str,
) -> Option<PathBuf> {
    let norm_file = norm_slash_path(cloud_file_path);
    let parent_cloud = norm_file.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
    let local_base = task.strm_output_dir.trim();

    let mut prefixes: Vec<(String, PathBuf)> = Vec::new();
    let monitor = norm_slash_path(&task.cloud_monitor_path);
    if !monitor.is_empty() && !local_base.is_empty() {
        prefixes.push((monitor, PathBuf::from(local_base)));
    }
    for m in &task.folder_mappings {
        let cp = norm_slash_path(&m.cloud_path);
        let sub = m.strm_sub_dir.trim();
        if !cp.is_empty() && !local_base.is_empty() {
            prefixes.push((
                cp,
                SyncCoordinator::resolve_mapping_strm_root(Path::new(local_base), sub),
            ));
        }
    }
    if prefixes.is_empty() && !local_base.is_empty() {
        prefixes.push((
            format!("/{}", drive.drive_name.trim_matches('/')),
            PathBuf::from(local_base),
        ));
    }
    prefixes.sort_by_key(|a| std::cmp::Reverse(a.0.len()));

    for (prefix, root) in prefixes {
        let p = prefix.trim_end_matches('/');
        if parent_cloud.eq_ignore_ascii_case(p) {
            return Some(root);
        }
        let with_slash = format!("{}/", p);
        if parent_cloud.len() >= with_slash.len()
            && parent_cloud[..with_slash.len()].eq_ignore_ascii_case(&with_slash)
        {
            let rel = &parent_cloud[with_slash.len()..];
            if let Ok(joined) = SyncCoordinator::join_rel(&root, rel) {
                return Some(joined);
            }
        }
    }
    None
}

fn rename_local_strm_and_paired_meta(
    dir: &Path,
    old_video_name: &str,
    new_video_name: &str,
) -> (usize, usize) {
    let dir_io = to_windows_io_path(dir);
    if !dir_io.is_dir() {
        return (0, 0);
    }
    let old_stem = Path::new(old_video_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(old_video_name);
    let new_stem = Path::new(new_video_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(new_video_name);

    let mut renamed_strms = 0usize;
    let mut renamed_meta = 0usize;

    let old_strm = dir.join(format!("{}.strm", old_stem));
    let new_strm = dir.join(format!("{}.strm", new_stem));
    if to_windows_io_path(&old_strm).is_file() && !to_windows_io_path(&new_strm).exists() {
        if let Ok(content) = std::fs::read_to_string(to_windows_io_path(&old_strm)) {
            let updated = if content.contains(old_video_name) {
                content.replace(old_video_name, new_video_name)
            } else {
                let enc_old: String =
                    url::form_urlencoded::byte_serialize(old_video_name.as_bytes()).collect();
                let enc_new: String =
                    url::form_urlencoded::byte_serialize(new_video_name.as_bytes()).collect();
                content.replace(&enc_old, &enc_new)
            };
            let _ = std::fs::write(to_windows_io_path(&old_strm), updated);
        }
        if std::fs::rename(to_windows_io_path(&old_strm), to_windows_io_path(&new_strm)).is_ok() {
            renamed_strms += 1;
        }
    }

    if let Ok(rd) = std::fs::read_dir(dir_io.as_ref()) {
        for ent in rd.flatten() {
            if !ent.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            let fname = ent.file_name().to_string_lossy().to_string();
            if fname.to_ascii_lowercase().ends_with(".strm") {
                continue;
            }
            if !is_paired_to_stem(&fname, old_stem) {
                continue;
            }
            if let Some(rest) = fname.strip_prefix(old_stem) {
                let next_meta_name = format!("{}{}", new_stem, rest);
                if validate_single_name(&next_meta_name).is_ok() {
                    let src_m = dir.join(&fname);
                    let dst_m = dir.join(&next_meta_name);
                    if !to_windows_io_path(&dst_m).exists()
                        && std::fs::rename(to_windows_io_path(&src_m), to_windows_io_path(&dst_m))
                            .is_ok()
                    {
                        renamed_meta += 1;
                    }
                }
            }
        }
    }
    (renamed_strms, renamed_meta)
}

pub async fn merge_version_filenames(
    coord: &SyncCoordinator,
    req: &MergeVersionsReq,
) -> Result<MergeVersionsResp> {
    let target = req.target_release_group.trim();
    validate_single_name(target).map_err(|e| anyhow!("目标制作组名称不合法: {}", e))?;
    if req.file_ids.is_empty() {
        return Ok(MergeVersionsResp::default());
    }
    let task = coord
        .db
        .get_task(&req.task_id)
        .await?
        .ok_or_else(|| anyhow!("同步任务不存在: {}", req.task_id))?;
    let drive = coord
        .db
        .get_drive(&task.drive_id)
        .await?
        .ok_or_else(|| anyhow!("关联网盘不存在: {}", task.drive_id))?;

    let mut out = MergeVersionsResp::default();
    let mut emby_events = Vec::new();
    let mut seen_ids = HashSet::new();

    for fid in &req.file_ids {
        let id = fid.trim();
        if id.is_empty() || !seen_ids.insert(id.to_string()) {
            continue;
        }
        let id_owned = id.to_string();
        let node_and_path = coord
            .db
            .run_blocking(move |db| {
                let node = db.get_node(&id_owned)?;
                let path = if node.is_some() {
                    db.resolve_node_path(&id_owned)?
                } else {
                    None
                };
                Ok((node, path))
            })
            .await?;
        let (Some(node), cloud_path_opt) = node_and_path else {
            out.skipped += 1;
            continue;
        };
        let Some(new_name) =
            replace_release_group_in_filename(&node.name, &req.source_release_groups, target)
        else {
            out.skipped += 1;
            continue;
        };

        match rename_item(
            coord,
            &FmRenameReq {
                medium: "gdrive".to_string(),
                drive_id: drive.drive_id.clone(),
                item_id: node.id.clone(),
                new_name: new_name.clone(),
            },
        )
        .await
        {
            Ok(()) => {
                out.renamed_cloud_files += 1;
                if let Some(cloud_path) = cloud_path_opt {
                    if let Some(local_dir) =
                        resolve_local_dir_for_cloud_file(&drive, &task, &cloud_path)
                    {
                        let old_n = node.name.clone();
                        let new_n = new_name.clone();
                        let local_dir_clone = local_dir.clone();
                        let (strms, metas) = tokio::task::spawn_blocking(move || {
                            rename_local_strm_and_paired_meta(&local_dir_clone, &old_n, &new_n)
                        })
                        .await
                        .unwrap_or((0, 0));
                        out.renamed_local_strms += strms;
                        out.renamed_local_meta_files += metas;
                        if req.refresh_emby && (strms > 0 || metas > 0) {
                            let new_stem = Path::new(&new_name)
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or(&new_name);
                            emby_events.push(DownstreamChangeEvent {
                                action: "update".to_string(),
                                media_kind: "strm".to_string(),
                                is_dir: false,
                                cloud_rel_path: cloud_path,
                                local_path: norm_slash_path(
                                    &local_dir
                                        .join(format!("{}.strm", new_stem))
                                        .to_string_lossy(),
                                ),
                                file_size: node.size,
                            });
                        }
                    }
                }
            }
            Err(err) => {
                out.errors.push(format!(
                    "重命名 '{}' -> '{}' 失败: {}",
                    node.name, new_name, err
                ));
            }
        }
    }

    if req.refresh_emby && !emby_events.is_empty() {
        if let Ok(cfg) = coord.db.load_config() {
            let roots = vec![norm_slash_path(&task.strm_output_dir)];
            let logs = coord
                .dispatcher
                .notify_emby_changes(&cfg.emby_servers, &emby_events, &roots)
                .await;
            for line in logs {
                coord.emit_log("INFO", "MediaMigrate", line);
            }
        }
    }
    Ok(out)
}
