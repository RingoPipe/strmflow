use super::full_sync::PendingMetaDl;
use super::incremental::{PendingBroadcast, PendingTaskDownstream};
#[cfg(test)]
use super::overlay::StagedTreeOverlay;
use super::overlay::{IncrementalApplySnapshot, ResolvedCloudChange};
use super::pool::ResolvedReadPool;
use super::SyncCoordinator;
use crate::metadata::*;
use crate::models::*;
use crate::path_utils::norm_slash_path;
use crate::strm::*;
use anyhow::{anyhow, Result};
use chrono::Utc;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
#[cfg(test)]
use std::sync::Arc;
use std::time::Instant;
use uuid::Uuid;

impl SyncCoordinator {
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn apply_changes_to_task(
        &self,
        task: &SyncTask,
        acc: &GoogleAccount,
        drive: &DriveRecord,
        changes: &[ResolvedCloudChange],
        overlay: &StagedTreeOverlay,
        cfg: &AppConfig,
        mode_label: &str,
        dry_run: bool,
    ) -> Result<(SyncExecutionStats, Option<PendingTaskDownstream>)> {
        let mut cached_read_pool: Option<ResolvedReadPool> = None;
        let overlay = Arc::new(overlay.clone());
        let (stats, pd, maybe_batch, uploaded_nodes) = self
            .apply_changes_to_task_with_pool(
                task,
                acc,
                drive,
                changes,
                &overlay,
                cfg,
                mode_label,
                dry_run,
                &mut cached_read_pool,
            )
            .await?;
        if maybe_batch.is_some() || !uploaded_nodes.is_empty() {
            self.db
                .run_blocking_write(move |db| {
                    if let Some(batch) = maybe_batch {
                        db.save_pending_approval(&batch)?;
                    }
                    for up_node in uploaded_nodes {
                        let _ = db.upsert_node(&up_node);
                    }
                    Ok(())
                })
                .await?;
        }
        Ok((stats, pd))
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn apply_changes_to_task_with_pool(
        &self,
        task: &SyncTask,
        acc: &GoogleAccount,
        drive: &DriveRecord,
        changes: &[ResolvedCloudChange],
        overlay: &Arc<StagedTreeOverlay>,
        cfg: &AppConfig,
        mode_label: &str,
        dry_run: bool,
        cached_read_pool: &mut Option<ResolvedReadPool>,
    ) -> Result<(
        SyncExecutionStats,
        Option<PendingTaskDownstream>,
        Option<PendingApprovalBatch>,
        Vec<CloudNode>,
    )> {
        let drive_id_owned = drive.drive_id.clone();
        let changes_owned = changes.to_vec();
        let overlay_owned = Arc::clone(overlay);
        let apply_snapshot = self
            .db
            .run_blocking(move |bdb| {
                Ok(Self::build_incremental_apply_snapshot(
                    &bdb,
                    &drive_id_owned,
                    &changes_owned,
                    &overlay_owned,
                ))
            })
            .await?;
        self.apply_changes_to_task_with_pool_snapshot(
            task,
            acc,
            drive,
            changes,
            &apply_snapshot,
            cfg,
            mode_label,
            dry_run,
            cached_read_pool,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn apply_changes_to_task_with_pool_snapshot(
        &self,
        task: &SyncTask,
        acc: &GoogleAccount,
        drive: &DriveRecord,
        changes: &[ResolvedCloudChange],
        apply_snapshot: &IncrementalApplySnapshot,
        cfg: &AppConfig,
        mode_label: &str,
        dry_run: bool,
        cached_read_pool: &mut Option<ResolvedReadPool>,
    ) -> Result<(
        SyncExecutionStats,
        Option<PendingTaskDownstream>,
        Option<PendingApprovalBatch>,
        Vec<CloudNode>,
    )> {
        let t0 = Instant::now();
        let mut extra_broadcasts: Vec<PendingBroadcast> = Vec::new();
        let mut deferred_pending_approval: Option<PendingApprovalBatch> = None;
        let mut deferred_uploaded_nodes: Vec<CloudNode> = Vec::new();
        let mut stats = SyncExecutionStats {
            task_id: task.id.clone(),
            task_name: task.name.clone(),
            mode: mode_label.to_string(),
            dry_run,
            ..Default::default()
        };

        let base_strm_root = PathBuf::from(&task.strm_output_dir);
        let strm_exts = parse_ext_set(&task.strm_exts);
        let meta_exts = parse_ext_set(&task.meta_exts);
        let upload_exts = parse_ext_set(&task.upload_meta_whitelist);
        let exclude_kws = parse_keywords(&task.exclude_keywords);
        let min_bytes = (task.min_video_size_mb as i64) * 1024 * 1024;
        let mappings = task.effective_mappings();

        // (local_strm_path, rel_label, mapping_strm_root, cloud_full_path)
        let mut pending_strm_deletes: Vec<(PathBuf, String, PathBuf, String)> = Vec::new();
        // (local_folder_path, rel_label, est_count, mapping_strm_root, cloud_full_path)
        let mut pending_folder_deletes: Vec<(PathBuf, String, usize, PathBuf, String)> = Vec::new();
        // (node, full_cloud_path, rel_path, mapping_strm_root, scoped_task)
        let mut create_candidates: Vec<(CloudNode, String, String, PathBuf, SyncTask)> = Vec::new();
        // (local_dir_path, cloud_full_path) for folder-level downstream coalescing
        let mut created_or_moved_dirs: Vec<(PathBuf, String)> = Vec::new();
        let mut protected_roots: Vec<String> = Vec::new();
        let mut downstream_events: Vec<DownstreamChangeEvent> = Vec::new();
        let mut strm_roots: Vec<PathBuf> = Vec::new();

        for m in &mappings {
            let monitor_prefix = Self::normalize_monitor_prefix(&drive.drive_name, &m.cloud_path);
            let m_strm_root = Self::resolve_mapping_strm_root(&base_strm_root, &m.strm_sub_dir);
            protected_roots.push(norm_slash_path(&m_strm_root.to_string_lossy()));
            protected_roots.push(norm_slash_path(&monitor_prefix));
            strm_roots.push(m_strm_root.clone());

            let mut scoped_task = task.clone();
            scoped_task.local_mount_root =
                Self::resolve_mapping_mount_root(task, &drive.drive_name, m);

            for ch in changes {
                let old_rel = ch
                    .old_path
                    .as_deref()
                    .and_then(|p| Self::strip_monitor_scope(p, &monitor_prefix));
                let new_rel = ch
                    .new_path
                    .as_deref()
                    .and_then(|p| Self::strip_monitor_scope(p, &monitor_prefix));

                match (old_rel, new_rel) {
                    (None, None) => continue,

                    (None, Some(n_rel)) => {
                        if ch.is_dir {
                            if !n_rel.is_empty() {
                                match Self::join_rel(&m_strm_root, &n_rel) {
                                    Ok(new_local_dir) => {
                                        let new_cloud_dir = format!(
                                            "{}/{}",
                                            monitor_prefix.trim_end_matches('/'),
                                            n_rel
                                        );
                                        created_or_moved_dirs.push((new_local_dir, new_cloud_dir));
                                    }
                                    Err(e) => {
                                        tracing::warn!(
                                            rel = %n_rel,
                                            error = %e,
                                            "Skipping unsafe new directory path in incremental sync"
                                        );
                                        stats.errors.push(format!("{}: {}", n_rel, e));
                                    }
                                }
                            }
                            if let Some(descendants) = apply_snapshot.dir_subtrees.get(&ch.file_id)
                            {
                                for (d_node, sub_rel) in descendants {
                                    if !d_node.is_dir {
                                        let combined_rel = if n_rel.is_empty() {
                                            sub_rel.clone()
                                        } else {
                                            format!("{}/{}", n_rel.trim_end_matches('/'), sub_rel)
                                        };
                                        let full_cp = format!(
                                            "{}/{}",
                                            monitor_prefix.trim_end_matches('/'),
                                            combined_rel
                                        );
                                        create_candidates.push((
                                            d_node.clone(),
                                            full_cp,
                                            combined_rel,
                                            m_strm_root.clone(),
                                            scoped_task.clone(),
                                        ));
                                    }
                                }
                            }
                        } else if let Some(ref node) = ch.new_node {
                            let full_cp = ch.new_path.clone().unwrap_or_default();
                            create_candidates.push((
                                node.clone(),
                                full_cp,
                                n_rel,
                                m_strm_root.clone(),
                                scoped_task.clone(),
                            ));
                        }
                    }

                    (Some(o_rel), None) => {
                        if !ch.old_parent_id.is_empty() && !ch.old_name.is_empty() {
                            let has_sibling = apply_snapshot
                                .surviving_siblings
                                .get(&(
                                    ch.old_parent_id.clone(),
                                    ch.old_name.clone(),
                                    ch.file_id.clone(),
                                ))
                                .copied()
                                .unwrap_or(false);
                            if has_sibling {
                                stats.duplicate_siblings_spared += 1;
                                stats
                                    .sample_actions
                                    .push(format!("[同名保护] 忽略删除 '{}'", o_rel));
                                continue;
                            }
                        }

                        let cloud_fp =
                            format!("{}/{}", monitor_prefix.trim_end_matches('/'), o_rel);
                        if ch.is_dir {
                            match Self::join_rel(&m_strm_root, &o_rel) {
                                Ok(local_folder) => {
                                    let folder_check = local_folder.clone();
                                    let est_opt = tokio::task::spawn_blocking(move || {
                                        if folder_check.exists() {
                                            Some(count_surviving_main_strms(&folder_check))
                                        } else {
                                            None
                                        }
                                    })
                                    .await
                                    .map_err(|e| {
                                        anyhow!("统计待删目录 STRM 数量任务异常: {}", e)
                                    })?;
                                    if let Some(est_strms) = est_opt {
                                        pending_folder_deletes.push((
                                            local_folder,
                                            o_rel,
                                            est_strms,
                                            m_strm_root.clone(),
                                            cloud_fp,
                                        ));
                                    }
                                }
                                Err(e) => {
                                    tracing::warn!(
                                        rel = %o_rel,
                                        error = %e,
                                        "Skipping unsafe folder delete path in incremental sync"
                                    );
                                    stats.errors.push(format!("{}: {}", o_rel, e));
                                }
                            }
                        } else {
                            let ext = file_ext_lower(&ch.old_name);
                            if strm_exts.contains(&ext) {
                                match target_strm_file_path(&m_strm_root, &o_rel) {
                                    Ok(sp) => {
                                        if tokio::fs::try_exists(&sp).await.unwrap_or(false) {
                                            pending_strm_deletes.push((
                                                sp,
                                                o_rel,
                                                m_strm_root.clone(),
                                                cloud_fp,
                                            ));
                                        }
                                    }
                                    Err(e) => {
                                        tracing::warn!(
                                            rel = %o_rel,
                                            error = %e,
                                            "Skipping unsafe STRM delete path in incremental sync"
                                        );
                                        stats.errors.push(format!("{}: {}", o_rel, e));
                                    }
                                }
                            } else if meta_exts.contains(&ext) {
                                let local_meta = match Self::join_rel(&m_strm_root, &o_rel) {
                                    Ok(p) => p,
                                    Err(e) => {
                                        tracing::warn!(
                                            rel = %o_rel,
                                            error = %e,
                                            "Skipping unsafe metadata delete path in incremental sync"
                                        );
                                        stats.errors.push(format!("{}: {}", o_rel, e));
                                        continue;
                                    }
                                };
                                let local_meta_exists =
                                    tokio::fs::try_exists(&local_meta).await.unwrap_or(false);
                                let dec = evaluate_alive_metadata(
                                    &scoped_task,
                                    AliveMetaInput {
                                        cloud_exists: false,
                                        local_exists: local_meta_exists,
                                        same_content: false,
                                        cloud_mtime: 0,
                                        local_mtime: 0,
                                        cloud_explicitly_deleted_event: true,
                                        allowed_for_upload: false,
                                    },
                                );
                                if dec == AliveMetaDecision::DeleteLocal && local_meta_exists {
                                    if !dry_run {
                                        let _ = tokio::fs::remove_file(&local_meta).await;
                                    }
                                    stats.meta_deleted_or_gc += 1;
                                    stats.sample_actions.push(format!("[-元数据] {}", o_rel));
                                    downstream_events.push(DownstreamChangeEvent {
                                        action: "delete".into(),
                                        media_kind: "metadata".into(),
                                        is_dir: false,
                                        cloud_rel_path: ch.old_path.clone().unwrap_or_default(),
                                        local_path: local_meta.to_string_lossy().to_string(),
                                        file_size: 0,
                                    });
                                }
                            }
                        }
                    }

                    (Some(o_rel), Some(n_rel)) => {
                        if o_rel != n_rel {
                            let cloud_fp =
                                format!("{}/{}", monitor_prefix.trim_end_matches('/'), o_rel);
                            if ch.is_dir {
                                // Surviving-sibling protection on directory rename/move: do NOT delete the old local
                                // folder if another live cloud sibling still occupies `(old_parent_id, old_name)`!
                                let has_old_sibling = !ch.old_parent_id.is_empty()
                                    && !ch.old_name.is_empty()
                                    && apply_snapshot
                                        .surviving_siblings
                                        .get(&(
                                            ch.old_parent_id.clone(),
                                            ch.old_name.clone(),
                                            ch.file_id.clone(),
                                        ))
                                        .copied()
                                        .unwrap_or(false);
                                if has_old_sibling {
                                    stats.duplicate_siblings_spared += 1;
                                    stats.sample_actions.push(format!(
                                        "[同名保护] 改名/移走保留旧目录 '{}'",
                                        o_rel
                                    ));
                                } else {
                                    match Self::join_rel(&m_strm_root, &o_rel) {
                                        Ok(old_folder) => {
                                            let folder_check = old_folder.clone();
                                            let est_opt = tokio::task::spawn_blocking(move || {
                                                if folder_check.exists() {
                                                    Some(count_surviving_main_strms(&folder_check))
                                                } else {
                                                    None
                                                }
                                            })
                                            .await
                                            .map_err(|e| {
                                                anyhow!("统计迁移旧目录 STRM 数量任务异常: {}", e)
                                            })?;
                                            if let Some(est) = est_opt {
                                                pending_folder_deletes.push((
                                                    old_folder,
                                                    o_rel,
                                                    est,
                                                    m_strm_root.clone(),
                                                    cloud_fp,
                                                ));
                                            }
                                        }
                                        Err(e) => {
                                            tracing::warn!(
                                                rel = %o_rel,
                                                error = %e,
                                                "Skipping unsafe old folder delete path on move/rename"
                                            );
                                            stats.errors.push(format!("{}: {}", o_rel, e));
                                        }
                                    }
                                }
                                if !n_rel.is_empty() {
                                    match Self::join_rel(&m_strm_root, &n_rel) {
                                        Ok(new_local_dir) => {
                                            let new_cloud_dir = format!(
                                                "{}/{}",
                                                monitor_prefix.trim_end_matches('/'),
                                                n_rel
                                            );
                                            created_or_moved_dirs
                                                .push((new_local_dir, new_cloud_dir));
                                        }
                                        Err(e) => {
                                            tracing::warn!(
                                                rel = %n_rel,
                                                error = %e,
                                                "Skipping unsafe new folder path on move/rename"
                                            );
                                            stats.errors.push(format!("{}: {}", n_rel, e));
                                        }
                                    }
                                }
                                if let Some(descendants) =
                                    apply_snapshot.dir_subtrees.get(&ch.file_id)
                                {
                                    for (d_node, sub_rel) in descendants {
                                        if !d_node.is_dir {
                                            let combined_rel = if n_rel.is_empty() {
                                                sub_rel.clone()
                                            } else {
                                                format!(
                                                    "{}/{}",
                                                    n_rel.trim_end_matches('/'),
                                                    sub_rel
                                                )
                                            };
                                            let full_cp = format!(
                                                "{}/{}",
                                                monitor_prefix.trim_end_matches('/'),
                                                combined_rel
                                            );
                                            create_candidates.push((
                                                d_node.clone(),
                                                full_cp,
                                                combined_rel,
                                                m_strm_root.clone(),
                                                scoped_task.clone(),
                                            ));
                                        }
                                    }
                                }
                            } else {
                                // Surviving-sibling protection on rename/move: do NOT delete the old local
                                // STRM/meta if another live cloud duplicate still occupies `(old_parent_id, old_name)`!
                                let has_old_sibling = !ch.old_parent_id.is_empty()
                                    && !ch.old_name.is_empty()
                                    && apply_snapshot
                                        .surviving_siblings
                                        .get(&(
                                            ch.old_parent_id.clone(),
                                            ch.old_name.clone(),
                                            ch.file_id.clone(),
                                        ))
                                        .copied()
                                        .unwrap_or(false);
                                if has_old_sibling {
                                    stats.duplicate_siblings_spared += 1;
                                    stats
                                        .sample_actions
                                        .push(format!("[同名保护] 改名/移走保留旧位 '{}'", o_rel));
                                } else {
                                    let old_ext = file_ext_lower(&ch.old_name);
                                    if strm_exts.contains(&old_ext) {
                                        match target_strm_file_path(&m_strm_root, &o_rel) {
                                            Ok(sp) => {
                                                pending_strm_deletes.push((
                                                    sp,
                                                    o_rel,
                                                    m_strm_root.clone(),
                                                    cloud_fp,
                                                ));
                                            }
                                            Err(e) => {
                                                tracing::warn!(
                                                    rel = %o_rel,
                                                    error = %e,
                                                    "Skipping unsafe old STRM delete path on move/rename"
                                                );
                                                stats.errors.push(format!("{}: {}", o_rel, e));
                                            }
                                        }
                                    } else if meta_exts.contains(&old_ext) {
                                        match Self::join_rel(&m_strm_root, &o_rel) {
                                            Ok(old_meta) => {
                                                let removed =
                                                    tokio::task::spawn_blocking(move || {
                                                        if old_meta.exists() {
                                                            if !dry_run {
                                                                let _ =
                                                                    std::fs::remove_file(&old_meta);
                                                            }
                                                            true
                                                        } else {
                                                            false
                                                        }
                                                    })
                                                    .await
                                                    .map_err(|e| {
                                                        anyhow!("清理迁移旧元数据任务异常: {}", e)
                                                    })?;
                                                if removed {
                                                    stats.meta_deleted_or_gc += 1;
                                                }
                                            }
                                            Err(e) => {
                                                tracing::warn!(
                                                    rel = %o_rel,
                                                    error = %e,
                                                    "Skipping unsafe old metadata delete path on move/rename"
                                                );
                                                stats.errors.push(format!("{}: {}", o_rel, e));
                                            }
                                        }
                                    }
                                }
                                if let Some(ref node) = ch.new_node {
                                    create_candidates.push((
                                        node.clone(),
                                        ch.new_path.clone().unwrap_or_default(),
                                        n_rel,
                                        m_strm_root.clone(),
                                        scoped_task.clone(),
                                    ));
                                }
                            }
                        } else if !ch.is_dir {
                            if let Some(ref node) = ch.new_node {
                                let ext = file_ext_lower(&node.name);
                                if strm_exts.contains(&ext)
                                    && ((node.md5_checksum != ch.old_md5
                                        && !node.md5_checksum.is_empty())
                                        || node.size != ch.old_size)
                                {
                                    let sp = match target_strm_file_path(&m_strm_root, &n_rel) {
                                        Ok(p) => p,
                                        Err(e) => {
                                            tracing::warn!(
                                                rel = %n_rel,
                                                error = %e,
                                                "Skipping unsafe wash-upgrade STRM path"
                                            );
                                            stats.errors.push(format!("{}: {}", n_rel, e));
                                            continue;
                                        }
                                    };
                                    let sp_bg = sp.clone();
                                    let refreshed = tokio::task::spawn_blocking(move || {
                                        if !sp_bg.exists() {
                                            return false;
                                        }
                                        if !dry_run {
                                            if let Ok(c) = std::fs::read(&sp_bg) {
                                                let _ = std::fs::write(&sp_bg, c);
                                            }
                                            if let (Some(pdir), Some(stem)) = (
                                                sp_bg.parent(),
                                                sp_bg.file_stem().and_then(|s| s.to_str()),
                                            ) {
                                                if let Ok(rd) = std::fs::read_dir(pdir) {
                                                    for e in rd.flatten() {
                                                        let fnm = e
                                                            .file_name()
                                                            .to_string_lossy()
                                                            .to_string();
                                                        if is_paired_to_stem(&fnm, stem)
                                                            && is_stream_tech_cache(&fnm)
                                                        {
                                                            let _ = std::fs::remove_file(e.path());
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        true
                                    })
                                    .await
                                    .map_err(|e| anyhow!("洗版刷新本地 STRM 任务异常: {}", e))?;
                                    if refreshed {
                                        stats.wash_upgrades_refreshed += 1;
                                        stats.sample_actions.push(format!("[洗版刷新] {}", n_rel));
                                        downstream_events.push(DownstreamChangeEvent {
                                            action: "wash_upgrade".into(),
                                            media_kind: "strm".into(),
                                            is_dir: false,
                                            cloud_rel_path: ch.new_path.clone().unwrap_or_default(),
                                            local_path: sp.to_string_lossy().to_string(),
                                            file_size: node.size,
                                        });
                                    }
                                } else if meta_exts.contains(&ext) {
                                    // Fast-skip pure permission/attribute touches on metadata files when
                                    // local file already exists and cloud md5/size did not change, avoiding
                                    // needless local disk MD5 hashing during permission storms.
                                    let local_meta = match Self::join_rel(&m_strm_root, &n_rel) {
                                        Ok(p) => p,
                                        Err(e) => {
                                            tracing::warn!(
                                                rel = %n_rel,
                                                error = %e,
                                                "Skipping unsafe metadata path in incremental sync"
                                            );
                                            stats.errors.push(format!("{}: {}", n_rel, e));
                                            continue;
                                        }
                                    };
                                    let cloud_unchanged = !node.md5_checksum.is_empty()
                                        && node.md5_checksum == ch.old_md5
                                        && node.size == ch.old_size;
                                    let local_exists = if cloud_unchanged {
                                        tokio::fs::try_exists(&local_meta).await.unwrap_or(false)
                                    } else {
                                        false
                                    };
                                    if !(local_exists && cloud_unchanged) {
                                        create_candidates.push((
                                            node.clone(),
                                            ch.new_path.clone().unwrap_or_default(),
                                            n_rel,
                                            m_strm_root.clone(),
                                            scoped_task.clone(),
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        let planned_strm_deletes: usize = pending_strm_deletes.len()
            + pending_folder_deletes
                .iter()
                .map(|(_, _, c, _, _)| *c)
                .sum::<usize>();
        let planned_strm_creates: usize = stats.strm_created
            + create_candidates
                .iter()
                .filter(|(node, _, _, _, _)| {
                    !node.is_dir
                        && strm_exts.contains(&file_ext_lower(&node.name))
                        && (node.size == 0 || node.size >= min_bytes)
                })
                .count();

        let need_circuit_breaker_check = !dry_run
            && task.circuit_breaker_enabled
            && planned_strm_deletes > 0
            && planned_strm_deletes > planned_strm_creates;
        let total_existing_strms = if need_circuit_breaker_check {
            tokio::task::spawn_blocking(move || {
                strm_roots
                    .iter()
                    .map(|r| count_surviving_main_strms(r))
                    .sum::<usize>()
            })
            .await
            .map_err(|e| anyhow!("统计存量 STRM 数量任务异常: {}", e))?
        } else {
            0
        };

        if let Some(reason) = if !need_circuit_breaker_check {
            None
        } else {
            Self::should_trigger_circuit_breaker(
                task.circuit_breaker_enabled,
                task.max_delete_count,
                task.max_delete_ratio,
                planned_strm_deletes,
                planned_strm_creates,
                total_existing_strms,
            )
        } {
            let batch = PendingApprovalBatch {
                id: Uuid::new_v4().to_string(),
                task_id: task.id.clone(),
                task_name: task.name.clone(),
                created_at: Utc::now(),
                reason,
                delete_strm_paths: pending_strm_deletes
                    .iter()
                    .map(|(p, _, _, _)| p.to_string_lossy().to_string())
                    .collect(),
                delete_folder_paths: pending_folder_deletes
                    .iter()
                    .map(|(p, _, _, _, _)| p.to_string_lossy().to_string())
                    .collect(),
            };
            stats.circuit_breaker_triggered = true;
            stats.pending_approval_id = Some(batch.id.clone());
            self.emit_log("WARN", "DeleteGuard", &batch.reason);
            extra_broadcasts.push(PendingBroadcast {
                event_kind: "circuit_breaker".into(),
                title: "StrmFlow 删除阈值拦截告警".into(),
                body: batch.reason.clone(),
            });
            deferred_pending_approval = Some(batch);
        } else {
            let meta_exts_bg = meta_exts.clone();
            let protect_subs = task.protect_subtitles_on_delete;
            let direct_fastpath = task.direct_folder_delete_fastpath;
            let enable_gc = task.enable_paired_orphan_gc;
            let clean_empty = task.clean_empty_folders;
            type DeleteBatchOutcome =
                (usize, usize, usize, Vec<String>, Vec<DownstreamChangeEvent>);
            let del_res = tokio::task::spawn_blocking(move || -> Result<DeleteBatchOutcome> {
                let mut folders_fast_deleted = 0usize;
                let mut strm_deleted = 0usize;
                let mut meta_deleted_or_gc = 0usize;
                let mut sample_actions: Vec<String> = Vec::new();
                let mut events: Vec<DownstreamChangeEvent> = Vec::new();
                let mut covered_folders: Vec<PathBuf> = Vec::new();

                for (folder_path, o_rel, _, m_strm_root, cloud_fp) in &pending_folder_deletes {
                    if !folder_path.exists() {
                        continue;
                    }
                    let f_res = smart_delete_local_folder_subtree(
                        m_strm_root,
                        folder_path,
                        &meta_exts_bg,
                        protect_subs,
                        direct_fastpath,
                        dry_run,
                    )?;
                    if f_res.used_direct_fastpath {
                        folders_fast_deleted += 1;
                    }
                    strm_deleted += f_res.deleted_strm_count;
                    meta_deleted_or_gc += f_res.deleted_meta_count;
                    covered_folders.push(folder_path.clone());
                    sample_actions.push(format!(
                        "[-目录] {} (-{} STRM)",
                        o_rel, f_res.deleted_strm_count
                    ));
                    events.push(DownstreamChangeEvent {
                        action: "delete".into(),
                        media_kind: "folder".into(),
                        is_dir: true,
                        cloud_rel_path: cloud_fp.clone(),
                        local_path: folder_path.to_string_lossy().to_string(),
                        file_size: 0,
                    });
                }

                let mut gc_batches_by_root: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
                for (sp, o_rel, m_strm_root, cloud_fp) in &pending_strm_deletes {
                    if covered_folders.iter().any(|cf| sp.starts_with(cf)) {
                        continue;
                    }
                    if sp.exists() {
                        if !dry_run {
                            let _ = std::fs::remove_file(sp);
                        }
                        strm_deleted += 1;
                        sample_actions.push(format!("[-STRM] {}", o_rel));
                        events.push(DownstreamChangeEvent {
                            action: "delete".into(),
                            media_kind: "strm".into(),
                            is_dir: false,
                            cloud_rel_path: cloud_fp.clone(),
                            local_path: sp.to_string_lossy().to_string(),
                            file_size: 0,
                        });
                        if enable_gc {
                            gc_batches_by_root
                                .entry(m_strm_root.clone())
                                .or_default()
                                .push(sp.clone());
                        }
                    }
                }
                for (m_strm_root, batch_paths) in gc_batches_by_root {
                    if let Ok(gc_paths) = gc_after_strms_deleted_batch(
                        &m_strm_root,
                        &batch_paths,
                        protect_subs,
                        clean_empty,
                        dry_run,
                    ) {
                        meta_deleted_or_gc += gc_paths.len();
                    }
                }

                Ok((
                    folders_fast_deleted,
                    strm_deleted,
                    meta_deleted_or_gc,
                    sample_actions,
                    events,
                ))
            })
            .await
            .map_err(|e| anyhow!("执行本地删除任务异常: {}", e))??;

            stats.folders_fast_deleted += del_res.0;
            stats.strm_deleted += del_res.1;
            stats.meta_deleted_or_gc += del_res.2;
            stats.sample_actions.extend(del_res.3);
            downstream_events.extend(del_res.4);
        }

        enum CandidateEventSlot {
            Ready(DownstreamChangeEvent),
            PendingMeta(usize),
        }
        let mut candidate_events: Vec<CandidateEventSlot> = Vec::new();
        let mut pending_meta_dls: Vec<PendingMetaDl> = Vec::new();
        let mut staged_meta_dsts: HashSet<PathBuf> = HashSet::new();

        for (node, full_cp, rel_path, m_strm_root, scoped_task) in create_candidates {
            if is_excluded_by_keywords(&rel_path, &exclude_kws) {
                continue;
            }
            if scoped_task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&rel_path) {
                continue;
            }
            let ext = file_ext_lower(&node.name);
            if strm_exts.contains(&ext) {
                if node.size > 0 && node.size < min_bytes {
                    continue;
                }
                let strm_path = match target_strm_file_path(&m_strm_root, &rel_path) {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::warn!(
                            rel = %rel_path,
                            error = %e,
                            "Skipping unsafe STRM path in incremental sync"
                        );
                        stats.errors.push(format!("{}: {}", rel_path, e));
                        continue;
                    }
                };
                let link = build_strm_content(&scoped_task, &full_cp, &rel_path);
                match write_strm_if_changed_async(
                    strm_path.clone(),
                    link,
                    scoped_task.force_overwrite_strm,
                    dry_run,
                )
                .await?
                {
                    StrmWriteOutcome::Created => {
                        stats.strm_created += 1;
                        if stats.sample_actions.len() < 40 {
                            stats.sample_actions.push(format!("[+STRM] {}", rel_path));
                        }
                        candidate_events.push(CandidateEventSlot::Ready(DownstreamChangeEvent {
                            action: "create".into(),
                            media_kind: "strm".into(),
                            is_dir: false,
                            cloud_rel_path: full_cp,
                            local_path: strm_path.to_string_lossy().to_string(),
                            file_size: node.size,
                        }));
                    }
                    StrmWriteOutcome::Updated => {
                        stats.strm_updated += 1;
                        candidate_events.push(CandidateEventSlot::Ready(DownstreamChangeEvent {
                            action: "create".into(),
                            media_kind: "strm".into(),
                            is_dir: false,
                            cloud_rel_path: full_cp,
                            local_path: strm_path.to_string_lossy().to_string(),
                            file_size: node.size,
                        }));
                    }
                    StrmWriteOutcome::Unchanged => {}
                }
            } else if meta_exts.contains(&ext) {
                if let Some(dl_idx) = self
                    .stage_or_upload_cloud_meta_item(
                        &scoped_task,
                        acc,
                        &node,
                        &full_cp,
                        &rel_path,
                        &m_strm_root,
                        &upload_exts,
                        dry_run,
                        &mut stats,
                        &mut pending_meta_dls,
                        &mut staged_meta_dsts,
                        &mut deferred_uploaded_nodes,
                    )
                    .await
                {
                    candidate_events.push(CandidateEventSlot::PendingMeta(dl_idx));
                }
            }
        }

        if !pending_meta_dls.is_empty() {
            if cached_read_pool.is_none() {
                *cached_read_pool = Some(self.resolve_drive_read_pool_cached(drive, acc).await);
            }
            let read_pool = cached_read_pool.as_ref().expect("cached read pool");
            let mut dl_outcome = self
                .run_concurrent_meta_downloads(
                    pending_meta_dls,
                    &drive.drive_id,
                    read_pool,
                    task.num_threads,
                    task.meta_download_cap,
                    None,
                    None,
                )
                .await;
            stats.meta_downloaded += dl_outcome.downloaded;
            stats.errors.extend(dl_outcome.errors);
            for slot in candidate_events {
                match slot {
                    CandidateEventSlot::Ready(ev) => downstream_events.push(ev),
                    CandidateEventSlot::PendingMeta(idx) => {
                        if let Some(ev) = dl_outcome.events.get_mut(idx).and_then(|o| o.take()) {
                            downstream_events.push(ev);
                        }
                    }
                }
            }
        } else {
            for slot in candidate_events {
                if let CandidateEventSlot::Ready(ev) = slot {
                    downstream_events.push(ev);
                }
            }
        }

        if !created_or_moved_dirs.is_empty() {
            let existing_dirs = tokio::task::spawn_blocking(move || {
                created_or_moved_dirs
                    .into_iter()
                    .filter(|(local_dir, _)| local_dir.exists())
                    .collect::<Vec<_>>()
            })
            .await
            .map_err(|e| anyhow!("检查目录状态任务异常: {}", e))?;
            for (local_dir, cloud_dir) in existing_dirs {
                downstream_events.push(DownstreamChangeEvent {
                    action: "create".into(),
                    media_kind: "folder".into(),
                    is_dir: true,
                    cloud_rel_path: cloud_dir,
                    local_path: local_dir.to_string_lossy().to_string(),
                    file_size: 0,
                });
            }
        }

        stats.duration_ms = t0.elapsed().as_millis();

        let pending_downstream =
            if !dry_run && (!downstream_events.is_empty() || !extra_broadcasts.is_empty()) {
                if !downstream_events.is_empty() {
                    self.record_downstream_media_activities(
                        task,
                        &downstream_events,
                        stats.meta_deleted_or_gc,
                    )
                    .await;
                }
                Some(PendingTaskDownstream {
                    cfg: cfg.clone(),
                    task_name: task.name.clone(),
                    drive_id: drive.drive_id.clone(),
                    protected_roots,
                    downstream_events,
                    summary_title: "StrmFlow 增量同步通知".into(),
                    broadcast_event: "realtime_strm".into(),
                    broadcast_title: "StrmFlow 实时同步播报".into(),
                    stats: stats.clone(),
                    extra_broadcasts,
                })
            } else {
                None
            };

        Ok((
            stats,
            pending_downstream,
            deferred_pending_approval,
            deferred_uploaded_nodes,
        ))
    }
}
