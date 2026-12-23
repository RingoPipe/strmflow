use super::fs_move::count_local_media_for_item;
use super::types::{
    FmMoveInspectReq, FmMoveInspectResp, FmMoveTaskMatch, NonTaskStrmMode, ResolvedTaskBinding,
};
use crate::engine::SyncCoordinator;
use crate::models::{AppConfig, CloudNode, DriveRecord, SyncTask};
use crate::path_confinement::{
    resolve_allowed_existing_path_with_roots_for_data_dir,
    resolve_allowed_target_path_with_roots_for_data_dir,
};
use crate::path_utils::norm_slash_path;
use anyhow::Result;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn normalize_cloud_path(raw: &str) -> String {
    let norm = norm_slash_path(raw);
    if norm.is_empty() || norm == "/" {
        "/".to_string()
    } else if norm.starts_with('/') {
        norm
    } else {
        format!("/{}", norm)
    }
}

pub(super) fn match_cloud_path_to_task(
    drive: &DriveRecord,
    tasks: &[SyncTask],
    full_cloud_path: &str,
    enabled_only: bool,
) -> Option<ResolvedTaskBinding> {
    let norm_cloud = normalize_cloud_path(full_cloud_path);
    let mut best: Option<(usize, bool, ResolvedTaskBinding)> = None;

    for task in tasks {
        if task.drive_id != drive.drive_id || (enabled_only && !task.enabled) {
            continue;
        }
        let base_strm_root = PathBuf::from(task.strm_output_dir.trim());
        if base_strm_root.as_os_str().is_empty() {
            continue;
        }
        for mapping in task.effective_mappings() {
            let monitor_prefix =
                SyncCoordinator::normalize_monitor_prefix(&drive.drive_name, &mapping.cloud_path);
            let Some(rel_path) = SyncCoordinator::strip_monitor_scope(&norm_cloud, &monitor_prefix)
            else {
                continue;
            };
            let mapping_strm_root =
                SyncCoordinator::resolve_mapping_strm_root(&base_strm_root, &mapping.strm_sub_dir);
            let local_path = if rel_path.is_empty() {
                mapping_strm_root.clone()
            } else {
                let Ok(joined) = SyncCoordinator::join_rel(&mapping_strm_root, &rel_path) else {
                    continue;
                };
                joined
            };
            let score = monitor_prefix.len();
            let better = match &best {
                None => true,
                Some((best_score, best_enabled, _)) => {
                    score > *best_score || (score == *best_score && task.enabled && !*best_enabled)
                }
            };
            if better {
                best = Some((
                    score,
                    task.enabled,
                    ResolvedTaskBinding {
                        task: task.clone(),
                        mapping,
                        drive: drive.clone(),
                        monitor_prefix,
                        mapping_strm_root,
                        rel_path,
                        local_path,
                    },
                ));
            }
        }
    }
    best.map(|(_, _, binding)| binding)
}

pub(super) fn to_task_match(binding: &ResolvedTaskBinding) -> FmMoveTaskMatch {
    FmMoveTaskMatch {
        task_id: binding.task.id.clone(),
        task_name: binding.task.name.clone(),
        drive_id: binding.drive.drive_id.clone(),
        strm_root: norm_slash_path(&binding.mapping_strm_root.to_string_lossy()),
        mapping_cloud_path: binding.mapping.cloud_path.clone(),
        local_target_path: norm_slash_path(&binding.local_path.to_string_lossy()),
    }
}

pub(super) fn collect_allowed_roots_for_migration(
    cfg: &AppConfig,
    tasks: &[SyncTask],
) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for task in tasks {
        roots.extend(SyncCoordinator::collect_task_strm_roots(task));
    }
    for fm_root in &cfg.file_manager_roots {
        let p = fm_root.path.trim();
        if !p.is_empty() {
            roots.push(PathBuf::from(p));
        }
    }
    let def = cfg.strm_defaults.default_strm_output_root.trim();
    if !def.is_empty() {
        roots.push(PathBuf::from(def));
    }
    roots
}

pub(super) fn resolve_confined_local_dir(
    coord: &SyncCoordinator,
    raw: &str,
    allowed_roots: &[PathBuf],
    must_exist: bool,
) -> Result<PathBuf> {
    let data_dir = coord.db.data_dir();
    if must_exist {
        resolve_allowed_existing_path_with_roots_for_data_dir(data_dir, raw, allowed_roots)
    } else {
        resolve_allowed_target_path_with_roots_for_data_dir(data_dir, raw, allowed_roots)
    }
}

type InspectDbSnapshot = (
    AppConfig,
    Vec<SyncTask>,
    HashMap<String, DriveRecord>,
    HashMap<String, (CloudNode, Option<String>)>,
    String,
);

async fn load_inspect_snapshot(
    coord: &SyncCoordinator,
    req: &FmMoveInspectReq,
) -> Result<InspectDbSnapshot> {
    let src_did = req.src_drive_id.trim().to_string();
    let dst_did = req.dst_drive_id.trim().to_string();
    let item_ids = req.item_ids.clone();
    let dst_folder_id = req.dst_folder_id.trim().to_string();
    let dst_path_hint = req.dst_path.trim().to_string();
    coord
        .db
        .run_blocking(move |db| {
            let cfg = db.load_config()?;
            let tasks = db.list_tasks()?;
            let mut dmap = HashMap::new();
            for d in db.list_drives()? {
                dmap.insert(d.drive_id.clone(), d);
            }
            let id_refs: Vec<&str> = item_ids.iter().map(|s| s.trim()).collect();
            let nodes: HashMap<String, (CloudNode, Option<String>)> = db
                .get_nodes_with_paths_batch(&id_refs)?
                .into_iter()
                .filter(|(_, (node, _))| src_did.is_empty() || node.drive_id == src_did)
                .collect();
            let dst_resolved = if !dst_folder_id.is_empty() {
                db.resolve_node_path(&dst_folder_id)?
                    .filter(|p| !p.trim().is_empty())
                    .or_else(|| (!dst_path_hint.is_empty()).then_some(dst_path_hint.clone()))
                    .or_else(|| {
                        dmap.get(&dst_did)
                            .map(|dd| format!("/{}", dd.drive_name.trim_matches('/')))
                    })
                    .unwrap_or_default()
            } else if !dst_path_hint.is_empty() {
                dst_path_hint
            } else if let Some(dd) = dmap.get(&dst_did) {
                format!("/{}", dd.drive_name.trim_matches('/'))
            } else {
                String::new()
            };
            Ok((cfg, tasks, dmap, nodes, dst_resolved))
        })
        .await
}

fn build_inspect_reason(
    same_drive: bool,
    has_src: bool,
    has_dst: bool,
    total_meta: usize,
    total_strm: usize,
) -> String {
    if has_src && has_dst {
        if total_meta > 0 || total_strm > 0 {
            format!(
                "已识别源/目标同步任务（{}），预计无损搬移 {} 个本地元数据并按目标任务规则重建 STRM",
                if same_drive { "同盘" } else { "跨盘" },
                total_meta
            )
        } else {
            "已识别源/目标同步任务，但源本地目录下暂无可搬移元数据或 STRM".to_string()
        }
    } else if has_src || has_dst {
        "仅单侧命中同步任务；可手动开启并指定另一侧本地目录以联动迁移本地元数据".to_string()
    } else {
        "源与目标均未命中同步任务；可手动开启并指定本地源/目标目录进行元数据联动搬移".to_string()
    }
}

pub async fn inspect_fm_move_migration(
    coord: &SyncCoordinator,
    req: &FmMoveInspectReq,
) -> Result<FmMoveInspectResp> {
    let src_drive_id = req.src_drive_id.trim();
    let dst_drive_id = req.dst_drive_id.trim();
    let same_drive = !src_drive_id.is_empty() && src_drive_id == dst_drive_id;
    let (cfg, tasks, drives_map, src_nodes, dst_cloud_path) =
        load_inspect_snapshot(coord, req).await?;

    let allowed_roots = collect_allowed_roots_for_migration(&cfg, &tasks);
    let src_drive = drives_map.get(src_drive_id);
    let dst_drive = drives_map.get(dst_drive_id);

    let mut first_src_binding: Option<ResolvedTaskBinding> = None;
    let mut item_bindings = Vec::new();
    for id in &req.item_ids {
        let Some((node, opt_path)) = src_nodes.get(id.trim()) else {
            continue;
        };
        let binding = opt_path
            .as_deref()
            .and_then(|p| src_drive.and_then(|d| match_cloud_path_to_task(d, &tasks, p, false)));
        if first_src_binding.is_none() {
            first_src_binding = binding.clone();
        }
        item_bindings.push((node.name.clone(), node.is_dir, binding));
    }

    let dst_binding = (!dst_cloud_path.is_empty())
        .then(|| {
            dst_drive.and_then(|d| match_cloud_path_to_task(d, &tasks, &dst_cloud_path, false))
        })
        .flatten();

    let custom_src_dir = (!req.custom_src_local_dir.trim().is_empty())
        .then(|| {
            resolve_confined_local_dir(coord, req.custom_src_local_dir.trim(), &allowed_roots, true)
        })
        .transpose()?;
    let custom_dst_dir = (!req.custom_dst_local_dir.trim().is_empty())
        .then(|| {
            resolve_confined_local_dir(
                coord,
                req.custom_dst_local_dir.trim(),
                &allowed_roots,
                false,
            )
        })
        .transpose()?;

    let src_local_path = custom_src_dir
        .as_ref()
        .map(|p| norm_slash_path(&p.to_string_lossy()))
        .or_else(|| {
            first_src_binding.as_ref().map(|b| {
                let p = if item_bindings.len() == 1 {
                    b.local_path.clone()
                } else {
                    b.local_path
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| b.mapping_strm_root.clone())
                };
                norm_slash_path(&p.to_string_lossy())
            })
        })
        .unwrap_or_default();
    let dst_local_path = custom_dst_dir
        .as_ref()
        .map(|p| norm_slash_path(&p.to_string_lossy()))
        .or_else(|| {
            dst_binding
                .as_ref()
                .map(|b| norm_slash_path(&b.local_path.to_string_lossy()))
        })
        .unwrap_or_default();

    let dst_base_opt = custom_dst_dir
        .clone()
        .or_else(|| dst_binding.as_ref().map(|b| b.local_path.clone()));
    let inspect_items: Vec<(PathBuf, Option<PathBuf>, bool, String)> = item_bindings
        .iter()
        .filter_map(|(name, is_dir, binding)| {
            let src_p = custom_src_dir
                .as_ref()
                .and_then(|base| SyncCoordinator::join_rel(base, name).ok())
                .or_else(|| binding.as_ref().map(|b| b.local_path.clone()))?;
            let dst_p = dst_base_opt
                .as_ref()
                .and_then(|base| SyncCoordinator::join_rel(base, name).ok());
            Some((src_p, dst_p, *is_dir, name.clone()))
        })
        .collect();

    let (local_strm_count, local_meta_count, target_conflict_count) =
        tokio::task::spawn_blocking(move || {
            inspect_items.into_iter().fold(
                (0usize, 0usize, 0usize),
                |(s, m, c), (sp, dp, is_dir, name)| {
                    let sub = count_local_media_for_item(&sp, dp.as_deref(), is_dir, &name);
                    (
                        s + sub.strm_count,
                        m + sub.meta_count,
                        c + sub.conflict_count,
                    )
                },
            )
        })
        .await?;

    let both_tasks = first_src_binding.is_some() && dst_binding.is_some();
    let suggested_strm_mode = if dst_binding.is_some() {
        NonTaskStrmMode::RegenerateByTask
    } else {
        NonTaskStrmMode::MetaOnly
    };
    let default_enabled = both_tasks && (local_meta_count > 0 || local_strm_count > 0);
    let reason = build_inspect_reason(
        same_drive,
        first_src_binding.is_some(),
        dst_binding.is_some(),
        local_meta_count,
        local_strm_count,
    );

    Ok(FmMoveInspectResp {
        same_drive,
        src_task: first_src_binding.as_ref().map(to_task_match),
        dst_task: dst_binding.as_ref().map(to_task_match),
        src_local_path,
        dst_local_path,
        local_strm_count,
        local_meta_count,
        target_conflict_count,
        default_enabled,
        suggested_strm_mode,
        reason,
    })
}
