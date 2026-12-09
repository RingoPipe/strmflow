use super::SyncCoordinator;
use crate::gdrive::PoolCallCtx;
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::Semaphore;

impl SyncCoordinator {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn execute_dedupe_on_nodes(
        &self,
        drive: &DriveRecord,
        read_accts: Arc<Vec<GoogleAccount>>,
        read_pkey: String,
        read_strat: PoolScheduleStrategy,
        read_cd: u64,
        write_accts: Arc<Vec<GoogleAccount>>,
        write_pkey: String,
        write_strat: PoolScheduleStrategy,
        write_cd: u64,
        write_conc: usize,
        nodes_vec: Vec<CloudNode>,
        opts: &DriveDedupeOptions,
        control: Option<&JobControl>,
        job_id: Option<&str>,
    ) -> Result<(DriveDedupeReport, Vec<RcloneRefreshHint>)> {
        const MAX_REPORT_ACTIONS: usize = 300;
        let is_cancelled = || control.map(|c| c.is_cancelled()).unwrap_or(false);
        let t0 = Instant::now();
        let mut nodes_map: HashMap<String, CloudNode> =
            nodes_vec.into_iter().map(|n| (n.id.clone(), n)).collect();

        // Ephemeral in-memory adjacency index (parent_id -> child IDs) and cached directory paths
        let mut children_by_parent: HashMap<String, HashSet<String>> = HashMap::new();
        for n in nodes_map.values() {
            if n.id == drive.drive_id {
                continue;
            }
            children_by_parent
                .entry(n.parent_id.clone())
                .or_default()
                .insert(n.id.clone());
        }
        let mut path_cache: HashMap<String, (String, usize)> = HashMap::new();

        let drive_root_path = format!("/{}", drive.drive_name.trim_matches('/'));
        let scope_prefix = if opts.path_prefix.trim().is_empty() || opts.path_prefix.trim() == "/" {
            drive_root_path.clone()
        } else {
            Self::normalize_monitor_prefix(&drive.drive_name, &opts.path_prefix)
        };
        let scope_child_prefix = format!("{}/", scope_prefix.trim_end_matches('/'));

        let in_scope =
            |path: &str| -> bool { path == scope_prefix || path.starts_with(&scope_child_prefix) };
        let strictly_under_scope = |path: &str| -> bool { path.starts_with(&scope_child_prefix) };

        let mut report = DriveDedupeReport {
            drive_id: drive.drive_id.clone(),
            drive_name: drive.drive_name.clone(),
            dry_run: opts.dry_run,
            ..Default::default()
        };
        let mut rclone_hints: Vec<RcloneRefreshHint> = Vec::new();
        let mut failed_dirs: HashSet<String> = HashSet::new();
        let eff_conc = write_conc.max(1);

        let push_action = |report: &mut DriveDedupeReport,
                           kind: &str,
                           path: String,
                           node_id: String,
                           detail: String| {
            if report.actions.len() < MAX_REPORT_ACTIONS {
                report.actions.push(DedupeActionItem {
                    kind: kind.to_string(),
                    path,
                    node_id,
                    detail,
                });
            }
        };

        // ------------------------------------------------------------------
        // Step 1: Top-Down Iterative Recursive Duplicate Directory Merge
        // ------------------------------------------------------------------
        if opts.merge_duplicate_dirs {
            let mut dir_groups: HashMap<(String, String), HashSet<String>> = HashMap::new();
            for n in nodes_map.values() {
                if n.id == drive.drive_id || !n.is_dir || failed_dirs.contains(&n.id) {
                    continue;
                }
                dir_groups
                    .entry((n.parent_id.clone(), n.name.clone()))
                    .or_default()
                    .insert(n.id.clone());
            }

            // Depth-ordered worklist keyed by (pdepth, ppath, name, pid)
            let mut worklist: BTreeSet<(usize, String, String, String)> = BTreeSet::new();
            for ((pid, name), ids) in &dir_groups {
                if ids.len() <= 1 {
                    continue;
                }
                let (ppath, pdepth) = Self::resolve_path_cached(&nodes_map, &mut path_cache, pid);
                let group_path = format!("{}/{}", ppath.trim_end_matches('/'), name);
                if !in_scope(&group_path) {
                    continue;
                }
                worklist.insert((pdepth, ppath, name.clone(), pid.clone()));
            }

            let mut passes = 0usize;
            while passes < 20_000 {
                let Some((_depth, ppath, name, pid)) = worklist.pop_first() else {
                    break;
                };
                let mut ids: Vec<String> = match dir_groups.get(&(pid.clone(), name.clone())) {
                    Some(set) if set.len() > 1 => set
                        .iter()
                        .filter(|id| !failed_dirs.contains(*id) && nodes_map.contains_key(*id))
                        .cloned()
                        .collect(),
                    _ => continue,
                };
                if ids.len() <= 1 {
                    continue;
                }
                passes += 1;

                if is_cancelled() {
                    break;
                }
                if let Some(ctrl) = control {
                    if ctrl.wait_if_paused_or_cancelled().await {
                        break;
                    }
                }

                let group_path = format!("{}/{}", ppath.trim_end_matches('/'), name);
                ids.sort_by(|a, b| {
                    let ca = children_by_parent.get(a).map_or(0, HashSet::len);
                    let cb = children_by_parent.get(b).map_or(0, HashSet::len);
                    let ma = nodes_map.get(a).map(|n| n.modified_time).unwrap_or(0);
                    let mb = nodes_map.get(b).map(|n| n.modified_time).unwrap_or(0);
                    cb.cmp(&ca).then_with(|| mb.cmp(&ma)).then_with(|| a.cmp(b))
                });

                let primary_id = ids[0].clone();
                let secondary_ids: Vec<String> = ids[1..].to_vec();
                let mut merged_any_secondary = false;

                for sec_id in secondary_ids {
                    let sec_children: Vec<CloudNode> = children_by_parent
                        .get(&sec_id)
                        .map(|cids| {
                            cids.iter()
                                .filter_map(|cid| nodes_map.get(cid).cloned())
                                .collect()
                        })
                        .unwrap_or_default();

                    let mut all_moved_ok = true;
                    if opts.dry_run {
                        for child in sec_children {
                            let child_path = format!("{}/{}", group_path, child.name);
                            if let Some(entry) = nodes_map.get_mut(&child.id) {
                                entry.parent_id = primary_id.clone();
                            }
                            if let Some(sec_set) = children_by_parent.get_mut(&sec_id) {
                                sec_set.remove(&child.id);
                            }
                            children_by_parent
                                .entry(primary_id.clone())
                                .or_default()
                                .insert(child.id.clone());
                            if child.is_dir && !failed_dirs.contains(&child.id) {
                                let old_key = (sec_id.clone(), child.name.clone());
                                if let Some(old_group) = dir_groups.get_mut(&old_key) {
                                    old_group.remove(&child.id);
                                    if old_group.is_empty() {
                                        dir_groups.remove(&old_key);
                                    }
                                }
                                let new_key = (primary_id.clone(), child.name.clone());
                                let new_group = dir_groups.entry(new_key).or_default();
                                new_group.insert(child.id.clone());
                                if new_group.len() > 1 {
                                    let (prim_path, prim_depth) = Self::resolve_path_cached(
                                        &nodes_map,
                                        &mut path_cache,
                                        &primary_id,
                                    );
                                    let sub_group_path = format!(
                                        "{}/{}",
                                        prim_path.trim_end_matches('/'),
                                        child.name
                                    );
                                    if in_scope(&sub_group_path) {
                                        worklist.insert((
                                            prim_depth,
                                            prim_path,
                                            child.name.clone(),
                                            primary_id.clone(),
                                        ));
                                    }
                                }
                            }
                            report.children_moved += 1;
                            push_action(
                                &mut report,
                                "move_child",
                                child_path,
                                child.id,
                                format!("从重复目录 {} 移入主目录 {}", sec_id, primary_id),
                            );
                        }
                    } else if !sec_children.is_empty() {
                        let sem = Arc::new(Semaphore::new(eff_conc.min(sec_children.len())));
                        let mut handles = Vec::with_capacity(sec_children.len());
                        for child in sec_children {
                            let permit = sem.clone().acquire_owned().await?;
                            if let Some(ctrl) = control {
                                if ctrl.wait_if_paused_or_cancelled().await {
                                    drop(permit);
                                    all_moved_ok = false;
                                    break;
                                }
                            }
                            let hub = self.gdrive.clone();
                            let w_accts = write_accts.clone();
                            let w_pk = write_pkey.clone();
                            let did = drive.drive_id.clone();
                            let s_id = sec_id.clone();
                            let p_id = primary_id.clone();
                            let gp = group_path.clone();
                            let child_is_dir = child.is_dir;
                            let child_name = child.name.clone();
                            handles.push(tokio::spawn(async move {
                                let _permit = permit;
                                let child_path = format!("{}/{}", gp, child_name);
                                let res = hub
                                    .move_file_parent_pooled(
                                        PoolCallCtx {
                                            candidates: &w_accts,
                                            pool_key: &w_pk,
                                            strategy: write_strat,
                                            cooldown_base_secs: write_cd,
                                        },
                                        &did,
                                        &child.id,
                                        &s_id,
                                        &p_id,
                                    )
                                    .await;
                                (child.id, child_name, child_is_dir, child_path, res)
                            }));
                        }
                        for h in handles {
                            if let Ok((cid, child_name, child_is_dir, child_path, res)) = h.await {
                                match res {
                                    Ok(()) => {
                                        if let Some(entry) = nodes_map.get_mut(&cid) {
                                            entry.parent_id = primary_id.clone();
                                        }
                                        if let Some(sec_set) = children_by_parent.get_mut(&sec_id) {
                                            sec_set.remove(&cid);
                                        }
                                        children_by_parent
                                            .entry(primary_id.clone())
                                            .or_default()
                                            .insert(cid.clone());
                                        if child_is_dir && !failed_dirs.contains(&cid) {
                                            let old_key = (sec_id.clone(), child_name.clone());
                                            if let Some(old_group) = dir_groups.get_mut(&old_key) {
                                                old_group.remove(&cid);
                                                if old_group.is_empty() {
                                                    dir_groups.remove(&old_key);
                                                }
                                            }
                                            let new_key = (primary_id.clone(), child_name.clone());
                                            let new_group = dir_groups.entry(new_key).or_default();
                                            new_group.insert(cid.clone());
                                            if new_group.len() > 1 {
                                                let (prim_path, prim_depth) =
                                                    Self::resolve_path_cached(
                                                        &nodes_map,
                                                        &mut path_cache,
                                                        &primary_id,
                                                    );
                                                let sub_group_path = format!(
                                                    "{}/{}",
                                                    prim_path.trim_end_matches('/'),
                                                    child_name
                                                );
                                                if in_scope(&sub_group_path) {
                                                    worklist.insert((
                                                        prim_depth,
                                                        prim_path,
                                                        child_name,
                                                        primary_id.clone(),
                                                    ));
                                                }
                                            }
                                        }
                                        report.children_moved += 1;
                                        push_action(
                                            &mut report,
                                            "move_child",
                                            child_path,
                                            cid,
                                            format!(
                                                "从重复目录 {} 移入主目录 {}",
                                                sec_id, primary_id
                                            ),
                                        );
                                    }
                                    Err(e) => {
                                        all_moved_ok = false;
                                        report.errors.push(format!(
                                            "移动子节点 '{}' ({}) 到主目录 {} 失败: {}",
                                            child_path, cid, primary_id, e
                                        ));
                                    }
                                }
                            }
                        }
                    }

                    if !all_moved_ok {
                        failed_dirs.insert(sec_id.clone());
                        if let Some(g) = dir_groups.get_mut(&(pid.clone(), name.clone())) {
                            g.remove(&sec_id);
                        }
                        continue;
                    }

                    // Before trashing secondary folder in live mode, confirm cloud folder is truly empty (read pool)
                    if !opts.dry_run {
                        match self
                            .gdrive
                            .has_any_live_child_pooled(
                                PoolCallCtx {
                                    candidates: &read_accts,
                                    pool_key: &read_pkey,
                                    strategy: read_strat,
                                    cooldown_base_secs: read_cd,
                                },
                                &drive.drive_id,
                                drive.is_team_drive,
                                &sec_id,
                            )
                            .await
                        {
                            Ok(true) => {
                                failed_dirs.insert(sec_id.clone());
                                if let Some(g) = dir_groups.get_mut(&(pid.clone(), name.clone())) {
                                    g.remove(&sec_id);
                                }
                                report.errors.push(format!(
                                    "跳过回收重复目录 '{}' ({})：云端实查仍有未同步子项，请先增量同步后再重试",
                                    group_path, sec_id
                                ));
                                continue;
                            }
                            Ok(false) => {}
                            Err(e) => {
                                failed_dirs.insert(sec_id.clone());
                                if let Some(g) = dir_groups.get_mut(&(pid.clone(), name.clone())) {
                                    g.remove(&sec_id);
                                }
                                report.errors.push(format!(
                                    "校验重复目录 '{}' ({}) 云端内容失败: {}",
                                    group_path, sec_id, e
                                ));
                                continue;
                            }
                        }

                        if let Err(e) = self
                            .gdrive
                            .trash_file_pooled(
                                &write_accts,
                                &write_pkey,
                                write_strat,
                                write_cd,
                                &drive.drive_id,
                                &sec_id,
                            )
                            .await
                        {
                            failed_dirs.insert(sec_id.clone());
                            if let Some(g) = dir_groups.get_mut(&(pid.clone(), name.clone())) {
                                g.remove(&sec_id);
                            }
                            report.errors.push(format!(
                                "回收已搬空的重复目录 '{}' ({}) 失败: {}",
                                group_path, sec_id, e
                            ));
                            continue;
                        }
                    }

                    nodes_map.remove(&sec_id);
                    path_cache.remove(&sec_id);
                    children_by_parent.remove(&sec_id);
                    if let Some(parent_children) = children_by_parent.get_mut(&pid) {
                        parent_children.remove(&sec_id);
                    }
                    if let Some(g) = dir_groups.get_mut(&(pid.clone(), name.clone())) {
                        g.remove(&sec_id);
                    }
                    report.duplicate_dirs_trashed += 1;
                    merged_any_secondary = true;
                    push_action(
                        &mut report,
                        "trash_dup_dir",
                        group_path.clone(),
                        sec_id,
                        format!("已合并进主目录 {} 并移入回收站", primary_id),
                    );
                }

                if merged_any_secondary {
                    report.dirs_merged += 1;
                    rclone_hints.push(RcloneRefreshHint {
                        path: group_path.clone(),
                        is_dir: true,
                        is_deleted: false,
                    });
                    push_action(
                        &mut report,
                        "merge_dir",
                        group_path,
                        primary_id,
                        "同名目录已整合为主目录".to_string(),
                    );
                }
            }
        }

        // ------------------------------------------------------------------
        // Step 2 & Step 3: Plan independent file ops (0B / Identical / Mismatch / Standalone 0B)
        // ------------------------------------------------------------------
        #[derive(Clone, Copy)]
        enum FileOpCounter {
            ZeroByte,
            Identical,
            MismatchTrash,
        }
        enum PlannedFileOp {
            Trash {
                node_id: String,
                fpath: String,
                hint_path: String,
                hint_is_dir: bool,
                hint_is_deleted: bool,
                action_kind: &'static str,
                detail: String,
                err_prefix: &'static str,
                counter: FileOpCounter,
            },
            Rename {
                node_id: String,
                fpath: String,
                ppath: String,
                new_name: String,
                detail: String,
            },
        }
        let mut planned_file_ops: Vec<PlannedFileOp> = Vec::new();
        let mut planned_removed_ids: HashSet<String> = HashSet::new();

        let mut file_groups: HashMap<(String, String), Vec<CloudNode>> = HashMap::new();
        for n in nodes_map.values() {
            if n.id == drive.drive_id || n.is_dir {
                continue;
            }
            file_groups
                .entry((n.parent_id.clone(), n.name.clone()))
                .or_default()
                .push(n.clone());
        }

        let mut dup_file_groups: Vec<(String, String, String, Vec<CloudNode>)> = Vec::new();
        for ((pid, name), list) in file_groups {
            if list.len() <= 1 {
                continue;
            }
            let (ppath, _) = Self::resolve_path_cached(&nodes_map, &mut path_cache, &pid);
            let fpath = format!("{}/{}", ppath.trim_end_matches('/'), name);
            if !in_scope(&fpath) {
                continue;
            }
            dup_file_groups.push((ppath, pid, name, list));
        }
        dup_file_groups.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));

        let mut sibling_names_cache: HashMap<String, HashSet<String>> = HashMap::new();

        for (ppath, pid, name, list) in dup_file_groups {
            if is_cancelled() {
                break;
            }
            let fpath = format!("{}/{}", ppath.trim_end_matches('/'), name);
            let (zero_files, mut normal_files): (Vec<CloudNode>, Vec<CloudNode>) =
                list.into_iter().partition(is_truly_zero_byte_file);

            // 2a. Handle 0-byte files inside duplicate file groups
            if !zero_files.is_empty() {
                if !normal_files.is_empty() {
                    for zf in zero_files {
                        planned_removed_ids.insert(zf.id.clone());
                        planned_file_ops.push(PlannedFileOp::Trash {
                            node_id: zf.id,
                            fpath: fpath.clone(),
                            hint_path: fpath.clone(),
                            hint_is_dir: false,
                            hint_is_deleted: true,
                            action_kind: "trash_zero_file",
                            detail: "同目录存在正常非空文件，0B 空文件移入回收站".to_string(),
                            err_prefix: "回收同名0B空文件",
                            counter: FileOpCounter::ZeroByte,
                        });
                    }
                } else {
                    if opts.clean_zero_byte_files {
                        for zf in zero_files {
                            planned_removed_ids.insert(zf.id.clone());
                            planned_file_ops.push(PlannedFileOp::Trash {
                                node_id: zf.id,
                                fpath: fpath.clone(),
                                hint_path: ppath.clone(),
                                hint_is_dir: true,
                                hint_is_deleted: false,
                                action_kind: "trash_zero_file",
                                detail: "全组均为 0B 空文件，移入回收站".to_string(),
                                err_prefix: "回收0B空文件",
                                counter: FileOpCounter::ZeroByte,
                            });
                        }
                    } else if opts.dedupe_identical_files {
                        let mut zlist = zero_files;
                        zlist.sort_by(|a, b| {
                            b.modified_time
                                .cmp(&a.modified_time)
                                .then_with(|| a.id.cmp(&b.id))
                        });
                        let kept = &zlist[0];
                        for dup in &zlist[1..] {
                            planned_removed_ids.insert(dup.id.clone());
                            planned_file_ops.push(PlannedFileOp::Trash {
                                node_id: dup.id.clone(),
                                fpath: fpath.clone(),
                                hint_path: ppath.clone(),
                                hint_is_dir: true,
                                hint_is_deleted: false,
                                action_kind: "trash_identical_file",
                                detail: format!("保留最新 {}，重复副本移入回收站", kept.id),
                                err_prefix: "回收重复文件",
                                counter: FileOpCounter::Identical,
                            });
                        }
                    }
                    continue;
                }
            }

            if normal_files.len() <= 1 {
                continue;
            }

            // Default sort largest first, then newest modified_time, then id
            normal_files.sort_by(|a, b| {
                b.size
                    .cmp(&a.size)
                    .then_with(|| b.modified_time.cmp(&a.modified_time))
                    .then_with(|| a.id.cmp(&b.id))
            });

            let first_size = normal_files[0].size;
            let same_size = normal_files.iter().all(|n| n.size == first_size);
            let first_md5 = normal_files
                .iter()
                .map(|n| n.md5_checksum.as_str())
                .find(|m| !m.is_empty())
                .unwrap_or("");
            let same_md5 = first_md5.is_empty()
                || normal_files
                    .iter()
                    .all(|n| n.md5_checksum.is_empty() || n.md5_checksum == first_md5);

            if same_size && same_md5 {
                if !opts.dedupe_identical_files {
                    continue;
                }
                let kept = &normal_files[0];
                for dup in &normal_files[1..] {
                    planned_removed_ids.insert(dup.id.clone());
                    planned_file_ops.push(PlannedFileOp::Trash {
                        node_id: dup.id.clone(),
                        fpath: fpath.clone(),
                        hint_path: ppath.clone(),
                        hint_is_dir: true,
                        hint_is_deleted: false,
                        action_kind: "trash_identical_file",
                        detail: format!(
                            "内容一致 ({})，保留 {}，副本移入回收站",
                            Self::format_human_bytes(kept.size),
                            kept.id
                        ),
                        err_prefix: "回收重复文件",
                        counter: FileOpCounter::Identical,
                    });
                }
            } else {
                // 2c. Same filename but different size or MD5!
                let effective_policy = match opts.size_mismatch_policy {
                    SizeMismatchPolicy::SmartByType => {
                        if Self::is_video_filename_for_dedupe(&name) {
                            SizeMismatchPolicy::KeepLargest
                        } else {
                            SizeMismatchPolicy::KeepNewestValid
                        }
                    }
                    other => other,
                };

                match effective_policy {
                    SizeMismatchPolicy::KeepNewestValid => {
                        // 0B placeholders were already partitioned out above -> newest modified_time wins
                        normal_files.sort_by(|a, b| {
                            b.modified_time
                                .cmp(&a.modified_time)
                                .then_with(|| b.size.cmp(&a.size))
                                .then_with(|| a.id.cmp(&b.id))
                        });
                        let kept = &normal_files[0];
                        let policy_tag =
                            if opts.size_mismatch_policy == SizeMismatchPolicy::SmartByType {
                                "智能策略(元数据留最新)"
                            } else {
                                "保留最新且正常"
                            };
                        for dup in &normal_files[1..] {
                            planned_removed_ids.insert(dup.id.clone());
                            planned_file_ops.push(PlannedFileOp::Trash {
                                node_id: dup.id.clone(),
                                fpath: fpath.clone(),
                                hint_path: ppath.clone(),
                                hint_is_dir: true,
                                hint_is_deleted: false,
                                action_kind: "trash_older_file",
                                detail: format!(
                                    "{}：保留最新 {} ({}, {})，旧份 ({}, {}) 移入回收站",
                                    policy_tag,
                                    kept.id,
                                    Self::format_human_bytes(kept.size),
                                    Self::format_unix_ts_short(kept.modified_time),
                                    Self::format_human_bytes(dup.size),
                                    Self::format_unix_ts_short(dup.modified_time)
                                ),
                                err_prefix: "回收较旧同名文件",
                                counter: FileOpCounter::MismatchTrash,
                            });
                        }
                    }
                    SizeMismatchPolicy::KeepLargest | SizeMismatchPolicy::SmartByType => {
                        let kept = &normal_files[0];
                        let policy_tag =
                            if opts.size_mismatch_policy == SizeMismatchPolicy::SmartByType {
                                "智能策略(视频留最大)"
                            } else {
                                "大小不同"
                            };
                        for dup in &normal_files[1..] {
                            planned_removed_ids.insert(dup.id.clone());
                            planned_file_ops.push(PlannedFileOp::Trash {
                                node_id: dup.id.clone(),
                                fpath: fpath.clone(),
                                hint_path: ppath.clone(),
                                hint_is_dir: true,
                                hint_is_deleted: false,
                                action_kind: "trash_smaller_file",
                                detail: format!(
                                    "{}：保留最大份 {} ({})，本份 ({}) 移入回收站",
                                    policy_tag,
                                    kept.id,
                                    Self::format_human_bytes(kept.size),
                                    Self::format_human_bytes(dup.size)
                                ),
                                err_prefix: "回收较小同名文件",
                                counter: FileOpCounter::MismatchTrash,
                            });
                        }
                    }
                    SizeMismatchPolicy::RenameKeepAll => {
                        let kept = &normal_files[0];
                        let existing_sibling_names =
                            sibling_names_cache.entry(pid.clone()).or_insert_with(|| {
                                children_by_parent
                                    .get(&pid)
                                    .map(|cids| {
                                        cids.iter()
                                            .filter_map(|cid| {
                                                nodes_map.get(cid).map(|n| n.name.clone())
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default()
                            });
                        for dup in &normal_files[1..] {
                            let new_name =
                                Self::make_conflict_rename(&dup.name, existing_sibling_names);
                            existing_sibling_names.insert(new_name.clone());
                            planned_file_ops.push(PlannedFileOp::Rename {
                                node_id: dup.id.clone(),
                                fpath: fpath.clone(),
                                ppath: ppath.clone(),
                                new_name: new_name.clone(),
                                detail: format!(
                                    "大小不同 ({} vs {})，安全改名为 '{}' 共存",
                                    Self::format_human_bytes(dup.size),
                                    Self::format_human_bytes(kept.size),
                                    new_name
                                ),
                            });
                        }
                    }
                    SizeMismatchPolicy::Skip => {
                        let kept = &normal_files[0];
                        report.mismatch_groups_skipped += 1;
                        let sizes_desc = normal_files
                            .iter()
                            .map(|n| {
                                format!(
                                    "{}({}, {})",
                                    n.id,
                                    Self::format_human_bytes(n.size),
                                    Self::format_unix_ts_short(n.modified_time)
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(" / ");
                        push_action(
                            &mut report,
                            "skip_mismatch",
                            fpath.clone(),
                            kept.id.clone(),
                            format!("大小不同已跳过，留待人工核对：{}", sizes_desc),
                        );
                    }
                }
            }
        }

        // Step 3: Standalone 0-Byte Empty File Cleanup (excludes Google Docs/Shortcuts & already-planned items)
        if opts.clean_zero_byte_files && !is_cancelled() {
            let mut zero_candidates: Vec<(String, String)> = Vec::new();
            for n in nodes_map.values() {
                if n.id == drive.drive_id
                    || planned_removed_ids.contains(&n.id)
                    || !is_truly_zero_byte_file(n)
                {
                    continue;
                }
                let (fpath, _) =
                    Self::resolve_node_path_with_dir_cache(&nodes_map, &mut path_cache, n);
                if !in_scope(&fpath) {
                    continue;
                }
                zero_candidates.push((fpath, n.id.clone()));
            }
            zero_candidates.sort_by(|a, b| a.0.cmp(&b.0));

            for (fpath, zid) in zero_candidates {
                planned_file_ops.push(PlannedFileOp::Trash {
                    node_id: zid,
                    fpath: fpath.clone(),
                    hint_path: fpath,
                    hint_is_dir: false,
                    hint_is_deleted: true,
                    action_kind: "trash_zero_file",
                    detail: "0 字节空文件移入回收站".to_string(),
                    err_prefix: "回收独立0B空文件",
                    counter: FileOpCounter::ZeroByte,
                });
            }
        }

        // Execute planned file ops (dry-run in-memory, live mode via bounded concurrent write pool)
        if !planned_file_ops.is_empty() && !is_cancelled() {
            if opts.dry_run {
                for op in planned_file_ops {
                    match op {
                        PlannedFileOp::Trash {
                            node_id,
                            fpath,
                            hint_path,
                            hint_is_dir,
                            hint_is_deleted,
                            action_kind,
                            detail,
                            counter,
                            ..
                        } => {
                            if let Some(removed_node) = nodes_map.remove(&node_id) {
                                if let Some(siblings) =
                                    children_by_parent.get_mut(&removed_node.parent_id)
                                {
                                    siblings.remove(&node_id);
                                }
                            }
                            path_cache.remove(&node_id);
                            match counter {
                                FileOpCounter::ZeroByte => report.zero_byte_files_trashed += 1,
                                FileOpCounter::Identical => report.identical_files_trashed += 1,
                                FileOpCounter::MismatchTrash => report.mismatch_files_trashed += 1,
                            }
                            rclone_hints.push(RcloneRefreshHint {
                                path: hint_path,
                                is_dir: hint_is_dir,
                                is_deleted: hint_is_deleted,
                            });
                            push_action(&mut report, action_kind, fpath, node_id, detail);
                        }
                        PlannedFileOp::Rename {
                            node_id,
                            fpath,
                            ppath,
                            new_name,
                            detail,
                        } => {
                            if let Some(entry) = nodes_map.get_mut(&node_id) {
                                entry.name = new_name;
                            }
                            path_cache.remove(&node_id);
                            report.mismatch_files_renamed += 1;
                            rclone_hints.push(RcloneRefreshHint {
                                path: ppath,
                                is_dir: true,
                                is_deleted: false,
                            });
                            push_action(
                                &mut report,
                                "rename_conflict_file",
                                fpath,
                                node_id,
                                detail,
                            );
                        }
                    }
                }
            } else {
                let total_ops = planned_file_ops.len();
                let batch_conc = eff_conc.min(total_ops);
                let w_count = write_accts.len();
                if let Some(jid) = job_id {
                    self.update_job_progress(
                        jid,
                        format!(
                            "正在并发处理同名/空文件 0/{}（{} 并发 · {} 可写号）",
                            total_ops, batch_conc, w_count
                        ),
                        0,
                        Some(total_ops),
                    );
                }
                let sem = Arc::new(Semaphore::new(batch_conc));
                let done_cnt = Arc::new(AtomicUsize::new(0));
                let mut handles = Vec::with_capacity(total_ops);

                for op in planned_file_ops {
                    let permit = sem.clone().acquire_owned().await?;
                    if let Some(ctrl) = control {
                        if ctrl.wait_if_paused_or_cancelled().await {
                            drop(permit);
                            break;
                        }
                    }
                    let hub = self.gdrive.clone();
                    let w_accts = write_accts.clone();
                    let w_pk = write_pkey.clone();
                    let did = drive.drive_id.clone();
                    let coord = self.clone();
                    let jid_owned = job_id.map(|s| s.to_string());
                    let dc = done_cnt.clone();

                    handles.push(tokio::spawn(async move {
                        let _permit = permit;
                        let res = match &op {
                            PlannedFileOp::Trash { node_id, .. } => {
                                hub.trash_file_pooled(
                                    &w_accts,
                                    &w_pk,
                                    write_strat,
                                    write_cd,
                                    &did,
                                    node_id,
                                )
                                .await
                            }
                            PlannedFileOp::Rename {
                                node_id, new_name, ..
                            } => {
                                hub.rename_file_pooled(
                                    PoolCallCtx {
                                        candidates: &w_accts,
                                        pool_key: &w_pk,
                                        strategy: write_strat,
                                        cooldown_base_secs: write_cd,
                                    },
                                    &did,
                                    node_id,
                                    new_name,
                                )
                                .await
                            }
                        };
                        let done = dc.fetch_add(1, Ordering::Relaxed) + 1;
                        if let Some(ref jid) = jid_owned {
                            if done.is_multiple_of(5) || done == total_ops {
                                coord.update_job_progress(
                                    jid,
                                    format!(
                                        "正在并发处理同名/空文件 {}/{}（{} 并发 · {} 可写号）",
                                        done, total_ops, batch_conc, w_count
                                    ),
                                    done,
                                    Some(total_ops),
                                );
                            }
                        }
                        (op, res)
                    }));
                }

                for h in handles {
                    if let Ok((op, res)) = h.await {
                        match op {
                            PlannedFileOp::Trash {
                                node_id,
                                fpath,
                                hint_path,
                                hint_is_dir,
                                hint_is_deleted,
                                action_kind,
                                detail,
                                err_prefix,
                                counter,
                            } => match res {
                                Ok(()) => {
                                    if let Some(removed_node) = nodes_map.remove(&node_id) {
                                        if let Some(siblings) =
                                            children_by_parent.get_mut(&removed_node.parent_id)
                                        {
                                            siblings.remove(&node_id);
                                        }
                                    }
                                    path_cache.remove(&node_id);
                                    match counter {
                                        FileOpCounter::ZeroByte => {
                                            report.zero_byte_files_trashed += 1;
                                        }
                                        FileOpCounter::Identical => {
                                            report.identical_files_trashed += 1;
                                        }
                                        FileOpCounter::MismatchTrash => {
                                            report.mismatch_files_trashed += 1;
                                        }
                                    }
                                    rclone_hints.push(RcloneRefreshHint {
                                        path: hint_path,
                                        is_dir: hint_is_dir,
                                        is_deleted: hint_is_deleted,
                                    });
                                    push_action(&mut report, action_kind, fpath, node_id, detail);
                                }
                                Err(e) => {
                                    report.errors.push(format!(
                                        "{} '{}' ({}) 失败: {}",
                                        err_prefix, fpath, node_id, e
                                    ));
                                }
                            },
                            PlannedFileOp::Rename {
                                node_id,
                                fpath,
                                ppath,
                                new_name,
                                detail,
                            } => match res {
                                Ok(()) => {
                                    if let Some(entry) = nodes_map.get_mut(&node_id) {
                                        entry.name = new_name;
                                    }
                                    path_cache.remove(&node_id);
                                    report.mismatch_files_renamed += 1;
                                    rclone_hints.push(RcloneRefreshHint {
                                        path: ppath,
                                        is_dir: true,
                                        is_deleted: false,
                                    });
                                    push_action(
                                        &mut report,
                                        "rename_conflict_file",
                                        fpath,
                                        node_id,
                                        detail,
                                    );
                                }
                                Err(e) => {
                                    report.errors.push(format!(
                                        "重命名冲突文件 '{}' ({}) 为 '{}' 失败: {}",
                                        fpath, node_id, new_name, e
                                    ));
                                }
                            },
                        }
                    }
                }
            }
        }

        // ------------------------------------------------------------------
        // Step 4: Bottom-Up Empty Directory Cleanup (live cloud check via read pool, trash via write pool)
        // ------------------------------------------------------------------
        if opts.clean_empty_dirs {
            // Seed bottom-up depth queue from zero-child directories strictly under scope
            let mut empty_by_depth: BTreeMap<usize, BTreeSet<(String, String)>> = BTreeMap::new();
            for n in nodes_map.values() {
                if !n.is_dir
                    || n.id == drive.drive_id
                    || failed_dirs.contains(&n.id)
                    || children_by_parent.get(&n.id).map_or(0, HashSet::len) > 0
                {
                    continue;
                }
                let (dpath, depth) = Self::resolve_path_cached(&nodes_map, &mut path_cache, &n.id);
                if !strictly_under_scope(&dpath) {
                    continue;
                }
                empty_by_depth
                    .entry(depth)
                    .or_default()
                    .insert((dpath, n.id.clone()));
            }

            for _pass in 0..20_000usize {
                if is_cancelled() {
                    break;
                }
                let Some((_max_depth, layer_set)) = empty_by_depth.pop_last() else {
                    break;
                };
                let layer: Vec<(String, String)> = layer_set.into_iter().collect();

                let mut progressed = false;
                if opts.dry_run {
                    for (dpath, did) in layer {
                        if let Some(removed_node) = nodes_map.remove(&did) {
                            path_cache.remove(&did);
                            children_by_parent.remove(&did);
                            let pid = removed_node.parent_id;
                            if let Some(parent_children) = children_by_parent.get_mut(&pid) {
                                parent_children.remove(&did);
                            }
                            if children_by_parent.get(&pid).map_or(0, HashSet::len) == 0 {
                                if let Some(parent_node) = nodes_map.get(&pid) {
                                    if parent_node.is_dir
                                        && parent_node.id != drive.drive_id
                                        && !failed_dirs.contains(&parent_node.id)
                                    {
                                        let (ppath, pdepth) = Self::resolve_path_cached(
                                            &nodes_map,
                                            &mut path_cache,
                                            &pid,
                                        );
                                        if strictly_under_scope(&ppath) {
                                            empty_by_depth
                                                .entry(pdepth)
                                                .or_default()
                                                .insert((ppath, pid));
                                        }
                                    }
                                }
                            }
                        }
                        report.empty_dirs_trashed += 1;
                        progressed = true;
                        rclone_hints.push(RcloneRefreshHint {
                            path: dpath.clone(),
                            is_dir: true,
                            is_deleted: true,
                        });
                        push_action(
                            &mut report,
                            "trash_empty_dir",
                            dpath,
                            did,
                            "空目录移入回收站".to_string(),
                        );
                    }
                } else {
                    let sem = Arc::new(Semaphore::new(eff_conc.min(layer.len())));
                    let mut handles = Vec::with_capacity(layer.len());
                    for (dpath, did) in layer {
                        let permit = sem.clone().acquire_owned().await?;
                        if let Some(ctrl) = control {
                            if ctrl.wait_if_paused_or_cancelled().await {
                                drop(permit);
                                break;
                            }
                        }
                        let hub = self.gdrive.clone();
                        let r_accts = read_accts.clone();
                        let r_pk = read_pkey.clone();
                        let w_accts = write_accts.clone();
                        let w_pk = write_pkey.clone();
                        let drv_id = drive.drive_id.clone();
                        let is_td = drive.is_team_drive;
                        handles.push(tokio::spawn(async move {
                            let _permit = permit;
                            match hub
                                .has_any_live_child_pooled(
                                    PoolCallCtx {
                                        candidates: &r_accts,
                                        pool_key: &r_pk,
                                        strategy: read_strat,
                                        cooldown_base_secs: read_cd,
                                    },
                                    &drv_id,
                                    is_td,
                                    &did,
                                )
                                .await
                            {
                                Ok(true) => (did, dpath, Err("云端实查存在未同步子项".to_string())),
                                Ok(false) => {
                                    match hub
                                        .trash_file_pooled(
                                            &w_accts,
                                            &w_pk,
                                            write_strat,
                                            write_cd,
                                            &drv_id,
                                            &did,
                                        )
                                        .await
                                    {
                                        Ok(()) => (did, dpath, Ok(())),
                                        Err(e) => (did, dpath, Err(format!("回收失败: {}", e))),
                                    }
                                }
                                Err(e) => (did, dpath, Err(format!("校验云端内容失败: {}", e))),
                            }
                        }));
                    }
                    for h in handles {
                        if let Ok((did, dpath, res)) = h.await {
                            match res {
                                Ok(()) => {
                                    if let Some(removed_node) = nodes_map.remove(&did) {
                                        path_cache.remove(&did);
                                        children_by_parent.remove(&did);
                                        let pid = removed_node.parent_id;
                                        if let Some(parent_children) =
                                            children_by_parent.get_mut(&pid)
                                        {
                                            parent_children.remove(&did);
                                        }
                                        if children_by_parent.get(&pid).map_or(0, HashSet::len) == 0
                                        {
                                            if let Some(parent_node) = nodes_map.get(&pid) {
                                                if parent_node.is_dir
                                                    && parent_node.id != drive.drive_id
                                                    && !failed_dirs.contains(&parent_node.id)
                                                {
                                                    let (ppath, pdepth) = Self::resolve_path_cached(
                                                        &nodes_map,
                                                        &mut path_cache,
                                                        &pid,
                                                    );
                                                    if strictly_under_scope(&ppath) {
                                                        empty_by_depth
                                                            .entry(pdepth)
                                                            .or_default()
                                                            .insert((ppath, pid));
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    report.empty_dirs_trashed += 1;
                                    progressed = true;
                                    rclone_hints.push(RcloneRefreshHint {
                                        path: dpath.clone(),
                                        is_dir: true,
                                        is_deleted: true,
                                    });
                                    push_action(
                                        &mut report,
                                        "trash_empty_dir",
                                        dpath,
                                        did,
                                        "空目录移入回收站".to_string(),
                                    );
                                }
                                Err(reason) => {
                                    failed_dirs.insert(did.clone());
                                    report.errors.push(format!(
                                        "跳过回收空目录 '{}' ({})：{}",
                                        dpath, did, reason
                                    ));
                                }
                            }
                        }
                    }
                }
                if !progressed {
                    break;
                }
            }
        }

        if is_cancelled() {
            push_action(
                &mut report,
                "cancelled",
                drive.drive_name.clone(),
                String::new(),
                "整合任务已手动停止，已完成的操作已保留并同步刷新 Rclone".to_string(),
            );
        }

        // Count remaining duplicate groups inside scope after consolidation
        let mut rem_groups: HashMap<(String, String, bool), usize> = HashMap::new();
        for n in nodes_map.values() {
            if n.id == drive.drive_id {
                continue;
            }
            let (npath, _) = Self::resolve_node_path_with_dir_cache(&nodes_map, &mut path_cache, n);
            if !in_scope(&npath) {
                continue;
            }
            *rem_groups
                .entry((n.parent_id.clone(), n.name.clone(), n.is_dir))
                .or_insert(0) += 1;
        }
        report.remaining_duplicate_groups = rem_groups.values().filter(|&&c| c > 1).count();
        report.duration_ms = t0.elapsed().as_millis();
        Ok((report, rclone_hints))
    }
}
