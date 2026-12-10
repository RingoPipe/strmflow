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
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::Arc;
use std::time::Instant;
use uuid::Uuid;

struct PendingStrmDelete {
    local_path: PathBuf,
    rel_label: String,
    mapping_strm_root: PathBuf,
    cloud_full_path: String,
}

struct PendingFolderDelete {
    local_path: PathBuf,
    rel_label: String,
    est_strm_count: usize,
    mapping_strm_root: PathBuf,
    cloud_full_path: String,
}

struct CreateCandidate {
    node: CloudNode,
    full_cloud_path: String,
    rel_path: String,
    mapping_strm_root: PathBuf,
    scoped_task: SyncTask,
}

enum CandidateEventSlot {
    Ready(DownstreamChangeEvent),
    PendingMeta(usize),
}

struct TaskApplyRules {
    strm_exts: HashSet<String>,
    meta_exts: HashSet<String>,
    upload_exts: HashSet<String>,
    exclude_kws: Vec<String>,
    min_bytes: i64,
}

impl TaskApplyRules {
    fn from_task(task: &SyncTask) -> Self {
        Self {
            strm_exts: parse_ext_set(&task.strm_exts),
            meta_exts: parse_ext_set(&task.meta_exts),
            upload_exts: parse_ext_set(&task.upload_meta_whitelist),
            exclude_kws: parse_keywords(&task.exclude_keywords),
            min_bytes: (task.min_video_size_mb as i64) * 1024 * 1024,
        }
    }
}

#[derive(Default)]
struct TaskApplyPlan {
    pending_strm_deletes: Vec<PendingStrmDelete>,
    pending_folder_deletes: Vec<PendingFolderDelete>,
    create_candidates: Vec<CreateCandidate>,
    created_or_moved_dirs: Vec<(PathBuf, String)>,
    protected_roots: Vec<String>,
    downstream_events: Vec<DownstreamChangeEvent>,
    strm_roots: Vec<PathBuf>,
    extra_broadcasts: Vec<PendingBroadcast>,
}

struct LocalDeleteOutcome {
    folders_fast_deleted: usize,
    strm_deleted: usize,
    meta_deleted_or_gc: usize,
    sample_actions: Vec<String>,
    events: Vec<DownstreamChangeEvent>,
}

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
        let mut deferred_uploaded_nodes: Vec<CloudNode> = Vec::new();
        let mut stats = SyncExecutionStats {
            task_id: task.id.clone(),
            task_name: task.name.clone(),
            mode: mode_label.to_string(),
            dry_run,
            ..Default::default()
        };

        let base_strm_root = PathBuf::from(&task.strm_output_dir);
        let rules = TaskApplyRules::from_task(task);
        let mut plan = TaskApplyPlan::default();

        for mapping in &task.effective_mappings() {
            self.classify_mapping_changes(
                task,
                drive,
                mapping,
                &base_strm_root,
                changes,
                apply_snapshot,
                &rules,
                dry_run,
                &mut stats,
                &mut plan,
            )
            .await?;
        }

        let deferred_pending_approval = self
            .execute_or_guard_planned_deletes(task, &rules, dry_run, &mut stats, &mut plan)
            .await?;

        self.execute_create_candidates(
            task,
            acc,
            drive,
            &rules,
            dry_run,
            cached_read_pool,
            &mut stats,
            &mut plan,
            &mut deferred_uploaded_nodes,
        )
        .await?;

        Self::append_created_or_moved_dir_events(&mut plan).await?;

        stats.duration_ms = t0.elapsed().as_millis();

        let pending_downstream = self
            .build_task_apply_downstream(task, drive, cfg, dry_run, &stats, plan)
            .await;

        Ok((
            stats,
            pending_downstream,
            deferred_pending_approval,
            deferred_uploaded_nodes,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    async fn classify_mapping_changes(
        &self,
        task: &SyncTask,
        drive: &DriveRecord,
        mapping: &TaskFolderMapping,
        base_strm_root: &Path,
        changes: &[ResolvedCloudChange],
        apply_snapshot: &IncrementalApplySnapshot,
        rules: &TaskApplyRules,
        dry_run: bool,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) -> Result<()> {
        let monitor_prefix = Self::normalize_monitor_prefix(&drive.drive_name, &mapping.cloud_path);
        let m_strm_root = Self::resolve_mapping_strm_root(base_strm_root, &mapping.strm_sub_dir);
        plan.protected_roots
            .push(norm_slash_path(&m_strm_root.to_string_lossy()));
        plan.protected_roots.push(norm_slash_path(&monitor_prefix));
        plan.strm_roots.push(m_strm_root.clone());

        let mut scoped_task = task.clone();
        scoped_task.local_mount_root =
            Self::resolve_mapping_mount_root(task, &drive.drive_name, mapping);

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
                    Self::classify_added_change(
                        ch,
                        n_rel,
                        &monitor_prefix,
                        &m_strm_root,
                        &scoped_task,
                        apply_snapshot,
                        stats,
                        plan,
                    );
                }
                (Some(o_rel), None) => {
                    Self::classify_removed_change(
                        ch,
                        o_rel,
                        &monitor_prefix,
                        &m_strm_root,
                        &scoped_task,
                        apply_snapshot,
                        rules,
                        dry_run,
                        stats,
                        plan,
                    )
                    .await?;
                }
                (Some(o_rel), Some(n_rel)) => {
                    Self::classify_modified_change(
                        ch,
                        o_rel,
                        n_rel,
                        &monitor_prefix,
                        &m_strm_root,
                        &scoped_task,
                        apply_snapshot,
                        rules,
                        dry_run,
                        stats,
                        plan,
                    )
                    .await?;
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn classify_added_change(
        ch: &ResolvedCloudChange,
        n_rel: String,
        monitor_prefix: &str,
        m_strm_root: &Path,
        scoped_task: &SyncTask,
        apply_snapshot: &IncrementalApplySnapshot,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) {
        if !ch.is_dir {
            if let Some(ref node) = ch.new_node {
                plan.create_candidates.push(CreateCandidate {
                    node: node.clone(),
                    full_cloud_path: ch.new_path.clone().unwrap_or_default(),
                    rel_path: n_rel,
                    mapping_strm_root: m_strm_root.to_path_buf(),
                    scoped_task: scoped_task.clone(),
                });
            }
            return;
        }

        if !n_rel.is_empty() {
            Self::record_created_or_moved_dir(
                m_strm_root,
                &n_rel,
                monitor_prefix,
                "Skipping unsafe new directory path in incremental sync",
                stats,
                plan,
            );
        }
        Self::enqueue_dir_subtree_candidates(
            &ch.file_id,
            &n_rel,
            monitor_prefix,
            m_strm_root,
            scoped_task,
            apply_snapshot,
            plan,
        );
    }

    #[allow(clippy::too_many_arguments)]
    async fn classify_removed_change(
        ch: &ResolvedCloudChange,
        o_rel: String,
        monitor_prefix: &str,
        m_strm_root: &Path,
        scoped_task: &SyncTask,
        apply_snapshot: &IncrementalApplySnapshot,
        rules: &TaskApplyRules,
        dry_run: bool,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) -> Result<()> {
        if Self::has_surviving_sibling(ch, apply_snapshot) {
            stats.duplicate_siblings_spared += 1;
            stats
                .sample_actions
                .push(format!("[同名保护] 忽略删除 '{}'", o_rel));
            return Ok(());
        }

        let cloud_fp = format!("{}/{}", monitor_prefix.trim_end_matches('/'), o_rel);
        if ch.is_dir {
            Self::enqueue_folder_delete_if_exists(
                m_strm_root,
                o_rel,
                cloud_fp,
                "Skipping unsafe folder delete path in incremental sync",
                "统计待删目录 STRM 数量任务异常",
                stats,
                plan,
            )
            .await?;
            return Ok(());
        }

        let ext = file_ext_lower(&ch.old_name);
        if rules.strm_exts.contains(&ext) {
            match target_strm_file_path(m_strm_root, &o_rel) {
                Ok(sp) => {
                    if tokio::fs::try_exists(&sp).await.unwrap_or(false) {
                        plan.pending_strm_deletes.push(PendingStrmDelete {
                            local_path: sp,
                            rel_label: o_rel,
                            mapping_strm_root: m_strm_root.to_path_buf(),
                            cloud_full_path: cloud_fp,
                        });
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
        } else if rules.meta_exts.contains(&ext) {
            let local_meta = match Self::join_rel(m_strm_root, &o_rel) {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(
                        rel = %o_rel,
                        error = %e,
                        "Skipping unsafe metadata delete path in incremental sync"
                    );
                    stats.errors.push(format!("{}: {}", o_rel, e));
                    return Ok(());
                }
            };
            let local_meta_exists = tokio::fs::try_exists(&local_meta).await.unwrap_or(false);
            let dec = evaluate_alive_metadata(
                scoped_task,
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
                plan.downstream_events.push(DownstreamChangeEvent {
                    action: "delete".into(),
                    media_kind: "metadata".into(),
                    is_dir: false,
                    cloud_rel_path: ch.old_path.clone().unwrap_or_default(),
                    local_path: local_meta.to_string_lossy().to_string(),
                    file_size: 0,
                });
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn classify_modified_change(
        ch: &ResolvedCloudChange,
        o_rel: String,
        n_rel: String,
        monitor_prefix: &str,
        m_strm_root: &Path,
        scoped_task: &SyncTask,
        apply_snapshot: &IncrementalApplySnapshot,
        rules: &TaskApplyRules,
        dry_run: bool,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) -> Result<()> {
        if o_rel != n_rel {
            return Self::classify_moved_or_renamed_change(
                ch,
                o_rel,
                n_rel,
                monitor_prefix,
                m_strm_root,
                scoped_task,
                apply_snapshot,
                rules,
                dry_run,
                stats,
                plan,
            )
            .await;
        }
        if ch.is_dir {
            return Ok(());
        }
        let Some(ref node) = ch.new_node else {
            return Ok(());
        };

        let ext = file_ext_lower(&node.name);
        if rules.strm_exts.contains(&ext)
            && ((node.md5_checksum != ch.old_md5 && !node.md5_checksum.is_empty())
                || node.size != ch.old_size)
        {
            Self::refresh_wash_upgrade_strm(ch, node, &n_rel, m_strm_root, dry_run, stats, plan)
                .await?;
        } else if rules.meta_exts.contains(&ext) {
            // Fast-skip pure permission/attribute touches on metadata files when
            // local file already exists and cloud md5/size did not change, avoiding
            // needless local disk MD5 hashing during permission storms.
            let local_meta = match Self::join_rel(m_strm_root, &n_rel) {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(
                        rel = %n_rel,
                        error = %e,
                        "Skipping unsafe metadata path in incremental sync"
                    );
                    stats.errors.push(format!("{}: {}", n_rel, e));
                    return Ok(());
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
                plan.create_candidates.push(CreateCandidate {
                    node: node.clone(),
                    full_cloud_path: ch.new_path.clone().unwrap_or_default(),
                    rel_path: n_rel,
                    mapping_strm_root: m_strm_root.to_path_buf(),
                    scoped_task: scoped_task.clone(),
                });
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn classify_moved_or_renamed_change(
        ch: &ResolvedCloudChange,
        o_rel: String,
        n_rel: String,
        monitor_prefix: &str,
        m_strm_root: &Path,
        scoped_task: &SyncTask,
        apply_snapshot: &IncrementalApplySnapshot,
        rules: &TaskApplyRules,
        dry_run: bool,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) -> Result<()> {
        let cloud_fp = format!("{}/{}", monitor_prefix.trim_end_matches('/'), o_rel);
        if ch.is_dir {
            Self::enqueue_folder_delete_if_exists(
                m_strm_root,
                o_rel,
                cloud_fp,
                "Skipping unsafe old folder delete path on move/rename",
                "统计迁移旧目录 STRM 数量任务异常",
                stats,
                plan,
            )
            .await?;
            if !n_rel.is_empty() {
                Self::record_created_or_moved_dir(
                    m_strm_root,
                    &n_rel,
                    monitor_prefix,
                    "Skipping unsafe new folder path on move/rename",
                    stats,
                    plan,
                );
            }
            Self::enqueue_dir_subtree_candidates(
                &ch.file_id,
                &n_rel,
                monitor_prefix,
                m_strm_root,
                scoped_task,
                apply_snapshot,
                plan,
            );
            return Ok(());
        }

        // Surviving-sibling protection on rename/move: do NOT delete the old local
        // STRM/meta if another live cloud duplicate still occupies `(old_parent_id, old_name)`!
        if Self::has_surviving_sibling(ch, apply_snapshot) {
            stats.duplicate_siblings_spared += 1;
            stats
                .sample_actions
                .push(format!("[同名保护] 改名/移走保留旧位 '{}'", o_rel));
        } else {
            Self::handle_moved_file_old_location(
                ch,
                o_rel,
                cloud_fp,
                m_strm_root,
                rules,
                dry_run,
                stats,
                plan,
            )
            .await?;
        }
        if let Some(ref node) = ch.new_node {
            plan.create_candidates.push(CreateCandidate {
                node: node.clone(),
                full_cloud_path: ch.new_path.clone().unwrap_or_default(),
                rel_path: n_rel,
                mapping_strm_root: m_strm_root.to_path_buf(),
                scoped_task: scoped_task.clone(),
            });
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn handle_moved_file_old_location(
        ch: &ResolvedCloudChange,
        o_rel: String,
        cloud_fp: String,
        m_strm_root: &Path,
        rules: &TaskApplyRules,
        dry_run: bool,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) -> Result<()> {
        let old_ext = file_ext_lower(&ch.old_name);
        if rules.strm_exts.contains(&old_ext) {
            match target_strm_file_path(m_strm_root, &o_rel) {
                Ok(sp) => {
                    plan.pending_strm_deletes.push(PendingStrmDelete {
                        local_path: sp,
                        rel_label: o_rel,
                        mapping_strm_root: m_strm_root.to_path_buf(),
                        cloud_full_path: cloud_fp,
                    });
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
        } else if rules.meta_exts.contains(&old_ext) {
            let old_meta = match Self::join_rel(m_strm_root, &o_rel) {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(
                        rel = %o_rel,
                        error = %e,
                        "Skipping unsafe old metadata delete path on move/rename"
                    );
                    stats.errors.push(format!("{}: {}", o_rel, e));
                    return Ok(());
                }
            };
            let removed = tokio::task::spawn_blocking(move || {
                if !old_meta.exists() {
                    return false;
                }
                if !dry_run {
                    let _ = std::fs::remove_file(&old_meta);
                }
                true
            })
            .await
            .map_err(|e| anyhow!("清理迁移旧元数据任务异常: {}", e))?;
            if removed {
                stats.meta_deleted_or_gc += 1;
            }
        }
        Ok(())
    }

    async fn refresh_wash_upgrade_strm(
        ch: &ResolvedCloudChange,
        node: &CloudNode,
        n_rel: &str,
        m_strm_root: &Path,
        dry_run: bool,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) -> Result<()> {
        let sp = match target_strm_file_path(m_strm_root, n_rel) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!(
                    rel = %n_rel,
                    error = %e,
                    "Skipping unsafe wash-upgrade STRM path"
                );
                stats.errors.push(format!("{}: {}", n_rel, e));
                return Ok(());
            }
        };
        let sp_bg = sp.clone();
        let refreshed = tokio::task::spawn_blocking(move || {
            if !sp_bg.exists() {
                return false;
            }
            if dry_run {
                return true;
            }
            if let Ok(c) = std::fs::read(&sp_bg) {
                let _ = std::fs::write(&sp_bg, c);
            }
            let (Some(pdir), Some(stem)) =
                (sp_bg.parent(), sp_bg.file_stem().and_then(|s| s.to_str()))
            else {
                return true;
            };
            if let Ok(rd) = std::fs::read_dir(pdir) {
                for e in rd.flatten() {
                    let fnm = e.file_name().to_string_lossy().to_string();
                    if is_paired_to_stem(&fnm, stem) && is_stream_tech_cache(&fnm) {
                        let _ = std::fs::remove_file(e.path());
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
            plan.downstream_events.push(DownstreamChangeEvent {
                action: "wash_upgrade".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: ch.new_path.clone().unwrap_or_default(),
                local_path: sp.to_string_lossy().to_string(),
                file_size: node.size,
            });
        }
        Ok(())
    }

    fn has_surviving_sibling(
        ch: &ResolvedCloudChange,
        apply_snapshot: &IncrementalApplySnapshot,
    ) -> bool {
        !ch.old_parent_id.is_empty()
            && !ch.old_name.is_empty()
            && apply_snapshot
                .surviving_siblings
                .get(&(
                    ch.old_parent_id.clone(),
                    ch.old_name.clone(),
                    ch.file_id.clone(),
                ))
                .copied()
                .unwrap_or(false)
    }

    fn record_created_or_moved_dir(
        m_strm_root: &Path,
        n_rel: &str,
        monitor_prefix: &str,
        warn_msg: &str,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) {
        match Self::join_rel(m_strm_root, n_rel) {
            Ok(new_local_dir) => {
                let new_cloud_dir = format!("{}/{}", monitor_prefix.trim_end_matches('/'), n_rel);
                plan.created_or_moved_dirs
                    .push((new_local_dir, new_cloud_dir));
            }
            Err(e) => {
                tracing::warn!(rel = %n_rel, error = %e, "{}", warn_msg);
                stats.errors.push(format!("{}: {}", n_rel, e));
            }
        }
    }

    fn enqueue_dir_subtree_candidates(
        file_id: &str,
        n_rel: &str,
        monitor_prefix: &str,
        m_strm_root: &Path,
        scoped_task: &SyncTask,
        apply_snapshot: &IncrementalApplySnapshot,
        plan: &mut TaskApplyPlan,
    ) {
        let Some(descendants) = apply_snapshot.dir_subtrees.get(file_id) else {
            return;
        };
        for (d_node, sub_rel) in descendants {
            if d_node.is_dir {
                continue;
            }
            let combined_rel = if n_rel.is_empty() {
                sub_rel.clone()
            } else {
                format!("{}/{}", n_rel.trim_end_matches('/'), sub_rel)
            };
            let full_cp = format!("{}/{}", monitor_prefix.trim_end_matches('/'), combined_rel);
            plan.create_candidates.push(CreateCandidate {
                node: d_node.clone(),
                full_cloud_path: full_cp,
                rel_path: combined_rel,
                mapping_strm_root: m_strm_root.to_path_buf(),
                scoped_task: scoped_task.clone(),
            });
        }
    }

    async fn enqueue_folder_delete_if_exists(
        m_strm_root: &Path,
        o_rel: String,
        cloud_fp: String,
        warn_msg: &str,
        err_prefix: &str,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) -> Result<()> {
        match Self::join_rel(m_strm_root, &o_rel) {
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
                .map_err(|e| anyhow!("{}: {}", err_prefix, e))?;
                if let Some(est_strms) = est_opt {
                    plan.pending_folder_deletes.push(PendingFolderDelete {
                        local_path: local_folder,
                        rel_label: o_rel,
                        est_strm_count: est_strms,
                        mapping_strm_root: m_strm_root.to_path_buf(),
                        cloud_full_path: cloud_fp,
                    });
                }
            }
            Err(e) => {
                tracing::warn!(rel = %o_rel, error = %e, "{}", warn_msg);
                stats.errors.push(format!("{}: {}", o_rel, e));
            }
        }
        Ok(())
    }

    async fn execute_or_guard_planned_deletes(
        &self,
        task: &SyncTask,
        rules: &TaskApplyRules,
        dry_run: bool,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) -> Result<Option<PendingApprovalBatch>> {
        let planned_strm_deletes: usize = plan.pending_strm_deletes.len()
            + plan
                .pending_folder_deletes
                .iter()
                .map(|d| d.est_strm_count)
                .sum::<usize>();
        let planned_strm_creates: usize = stats.strm_created
            + plan
                .create_candidates
                .iter()
                .filter(|c| {
                    !c.node.is_dir
                        && rules.strm_exts.contains(&file_ext_lower(&c.node.name))
                        && (c.node.size == 0 || c.node.size >= rules.min_bytes)
                })
                .count();

        let need_circuit_breaker_check = !dry_run
            && task.circuit_breaker_enabled
            && planned_strm_deletes > 0
            && planned_strm_deletes > planned_strm_creates;
        let total_existing_strms = if need_circuit_breaker_check {
            let strm_roots = std::mem::take(&mut plan.strm_roots);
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

        let trigger_reason = if !need_circuit_breaker_check {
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
        };

        if let Some(reason) = trigger_reason {
            let batch = PendingApprovalBatch {
                id: Uuid::new_v4().to_string(),
                task_id: task.id.clone(),
                task_name: task.name.clone(),
                created_at: Utc::now(),
                reason,
                delete_strm_paths: plan
                    .pending_strm_deletes
                    .iter()
                    .map(|d| d.local_path.to_string_lossy().to_string())
                    .collect(),
                delete_folder_paths: plan
                    .pending_folder_deletes
                    .iter()
                    .map(|d| d.local_path.to_string_lossy().to_string())
                    .collect(),
            };
            stats.circuit_breaker_triggered = true;
            stats.pending_approval_id = Some(batch.id.clone());
            self.emit_log("WARN", "DeleteGuard", &batch.reason);
            plan.extra_broadcasts.push(PendingBroadcast {
                event_kind: "circuit_breaker".into(),
                title: "StrmFlow 删除阈值拦截告警".into(),
                body: batch.reason.clone(),
            });
            return Ok(Some(batch));
        }

        let del_res = Self::run_blocking_local_deletes(
            std::mem::take(&mut plan.pending_folder_deletes),
            std::mem::take(&mut plan.pending_strm_deletes),
            rules.meta_exts.clone(),
            task.protect_subtitles_on_delete,
            task.direct_folder_delete_fastpath,
            task.enable_paired_orphan_gc,
            task.clean_empty_folders,
            dry_run,
        )
        .await?;

        stats.folders_fast_deleted += del_res.folders_fast_deleted;
        stats.strm_deleted += del_res.strm_deleted;
        stats.meta_deleted_or_gc += del_res.meta_deleted_or_gc;
        stats.sample_actions.extend(del_res.sample_actions);
        plan.downstream_events.extend(del_res.events);
        Ok(None)
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_blocking_local_deletes(
        pending_folder_deletes: Vec<PendingFolderDelete>,
        pending_strm_deletes: Vec<PendingStrmDelete>,
        meta_exts_bg: HashSet<String>,
        protect_subs: bool,
        direct_fastpath: bool,
        enable_gc: bool,
        clean_empty: bool,
        dry_run: bool,
    ) -> Result<LocalDeleteOutcome> {
        tokio::task::spawn_blocking(move || -> Result<LocalDeleteOutcome> {
            let mut folders_fast_deleted = 0usize;
            let mut strm_deleted = 0usize;
            let mut meta_deleted_or_gc = 0usize;
            let mut sample_actions: Vec<String> = Vec::new();
            let mut events: Vec<DownstreamChangeEvent> = Vec::new();
            let mut covered_folders: Vec<PathBuf> = Vec::new();

            for item in &pending_folder_deletes {
                if !item.local_path.exists() {
                    continue;
                }
                let f_res = smart_delete_local_folder_subtree(
                    &item.mapping_strm_root,
                    &item.local_path,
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
                covered_folders.push(item.local_path.clone());
                sample_actions.push(format!(
                    "[-目录] {} (-{} STRM)",
                    item.rel_label, f_res.deleted_strm_count
                ));
                events.push(DownstreamChangeEvent {
                    action: "delete".into(),
                    media_kind: "folder".into(),
                    is_dir: true,
                    cloud_rel_path: item.cloud_full_path.clone(),
                    local_path: item.local_path.to_string_lossy().to_string(),
                    file_size: 0,
                });
            }

            let mut gc_batches_by_root: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
            for item in &pending_strm_deletes {
                if covered_folders
                    .iter()
                    .any(|cf| item.local_path.starts_with(cf))
                {
                    continue;
                }
                if !item.local_path.exists() {
                    continue;
                }
                if !dry_run {
                    let _ = std::fs::remove_file(&item.local_path);
                }
                strm_deleted += 1;
                sample_actions.push(format!("[-STRM] {}", item.rel_label));
                events.push(DownstreamChangeEvent {
                    action: "delete".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path: item.cloud_full_path.clone(),
                    local_path: item.local_path.to_string_lossy().to_string(),
                    file_size: 0,
                });
                if enable_gc {
                    gc_batches_by_root
                        .entry(item.mapping_strm_root.clone())
                        .or_default()
                        .push(item.local_path.clone());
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

            Ok(LocalDeleteOutcome {
                folders_fast_deleted,
                strm_deleted,
                meta_deleted_or_gc,
                sample_actions,
                events,
            })
        })
        .await
        .map_err(|e| anyhow!("执行本地删除任务异常: {}", e))?
    }

    #[allow(clippy::too_many_arguments)]
    async fn execute_create_candidates(
        &self,
        task: &SyncTask,
        acc: &GoogleAccount,
        drive: &DriveRecord,
        rules: &TaskApplyRules,
        dry_run: bool,
        cached_read_pool: &mut Option<ResolvedReadPool>,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
        deferred_uploaded_nodes: &mut Vec<CloudNode>,
    ) -> Result<()> {
        let mut candidate_events: Vec<CandidateEventSlot> = Vec::new();
        let mut pending_meta_dls: Vec<PendingMetaDl> = Vec::new();
        let mut staged_meta_dsts: HashSet<PathBuf> = HashSet::new();

        for cand in std::mem::take(&mut plan.create_candidates) {
            if is_excluded_by_keywords(&cand.rel_path, &rules.exclude_kws) {
                continue;
            }
            if cand.scoped_task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&cand.rel_path) {
                continue;
            }
            let ext = file_ext_lower(&cand.node.name);
            if rules.strm_exts.contains(&ext) {
                if cand.node.size > 0 && cand.node.size < rules.min_bytes {
                    continue;
                }
                let strm_path = match target_strm_file_path(&cand.mapping_strm_root, &cand.rel_path)
                {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::warn!(
                            rel = %cand.rel_path,
                            error = %e,
                            "Skipping unsafe STRM path in incremental sync"
                        );
                        stats.errors.push(format!("{}: {}", cand.rel_path, e));
                        continue;
                    }
                };
                let link =
                    build_strm_content(&cand.scoped_task, &cand.full_cloud_path, &cand.rel_path);
                let outcome = write_strm_if_changed_async(
                    strm_path.clone(),
                    link,
                    cand.scoped_task.force_overwrite_strm,
                    dry_run,
                )
                .await?;
                Self::record_strm_write_outcome(
                    outcome,
                    cand.full_cloud_path,
                    cand.rel_path,
                    strm_path,
                    cand.node.size,
                    stats,
                    &mut candidate_events,
                );
            } else if rules.meta_exts.contains(&ext) {
                if let Some(dl_idx) = self
                    .stage_or_upload_cloud_meta_item(
                        &cand.scoped_task,
                        acc,
                        &cand.node,
                        &cand.full_cloud_path,
                        &cand.rel_path,
                        &cand.mapping_strm_root,
                        &rules.upload_exts,
                        dry_run,
                        stats,
                        &mut pending_meta_dls,
                        &mut staged_meta_dsts,
                        deferred_uploaded_nodes,
                    )
                    .await
                {
                    candidate_events.push(CandidateEventSlot::PendingMeta(dl_idx));
                }
            }
        }

        self.flush_pending_meta_downloads(
            task,
            acc,
            drive,
            pending_meta_dls,
            candidate_events,
            cached_read_pool,
            stats,
            &mut plan.downstream_events,
        )
        .await;
        Ok(())
    }

    fn record_strm_write_outcome(
        outcome: StrmWriteOutcome,
        full_cp: String,
        rel_path: String,
        strm_path: PathBuf,
        file_size: i64,
        stats: &mut SyncExecutionStats,
        candidate_events: &mut Vec<CandidateEventSlot>,
    ) {
        match outcome {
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
                    file_size,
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
                    file_size,
                }));
            }
            StrmWriteOutcome::Unchanged => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn flush_pending_meta_downloads(
        &self,
        task: &SyncTask,
        acc: &GoogleAccount,
        drive: &DriveRecord,
        pending_meta_dls: Vec<PendingMetaDl>,
        candidate_events: Vec<CandidateEventSlot>,
        cached_read_pool: &mut Option<ResolvedReadPool>,
        stats: &mut SyncExecutionStats,
        downstream_events: &mut Vec<DownstreamChangeEvent>,
    ) {
        if pending_meta_dls.is_empty() {
            for slot in candidate_events {
                if let CandidateEventSlot::Ready(ev) = slot {
                    downstream_events.push(ev);
                }
            }
            return;
        }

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
    }

    async fn append_created_or_moved_dir_events(plan: &mut TaskApplyPlan) -> Result<()> {
        let created_or_moved_dirs = std::mem::take(&mut plan.created_or_moved_dirs);
        if created_or_moved_dirs.is_empty() {
            return Ok(());
        }
        let existing_dirs = tokio::task::spawn_blocking(move || {
            created_or_moved_dirs
                .into_iter()
                .filter(|(local_dir, _)| local_dir.exists())
                .collect::<Vec<_>>()
        })
        .await
        .map_err(|e| anyhow!("检查目录状态任务异常: {}", e))?;
        for (local_dir, cloud_dir) in existing_dirs {
            plan.downstream_events.push(DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "folder".into(),
                is_dir: true,
                cloud_rel_path: cloud_dir,
                local_path: local_dir.to_string_lossy().to_string(),
                file_size: 0,
            });
        }
        Ok(())
    }

    async fn build_task_apply_downstream(
        &self,
        task: &SyncTask,
        drive: &DriveRecord,
        cfg: &AppConfig,
        dry_run: bool,
        stats: &SyncExecutionStats,
        plan: TaskApplyPlan,
    ) -> Option<PendingTaskDownstream> {
        if dry_run || (plan.downstream_events.is_empty() && plan.extra_broadcasts.is_empty()) {
            return None;
        }
        if !plan.downstream_events.is_empty() {
            self.record_downstream_media_activities(
                task,
                &plan.downstream_events,
                stats.meta_deleted_or_gc,
            )
            .await;
        }
        Some(PendingTaskDownstream {
            cfg: cfg.clone(),
            task_name: task.name.clone(),
            drive_id: drive.drive_id.clone(),
            protected_roots: plan.protected_roots,
            downstream_events: plan.downstream_events,
            summary_title: "StrmFlow 增量同步通知".into(),
            broadcast_event: "realtime_strm".into(),
            broadcast_title: "StrmFlow 实时同步播报".into(),
            stats: stats.clone(),
            extra_broadcasts: plan.extra_broadcasts,
        })
    }
}
