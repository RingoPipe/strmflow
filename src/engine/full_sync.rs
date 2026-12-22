use super::full_sync_exec::{record_full_sync_metrics, FullSyncBodyArgs};
use super::helpers::{has_retryable_apply_errors, should_use_sync_rclone_barrier};
use super::incremental::PendingTaskDownstream;
use super::locks::{
    lock_mutex_cancellable, lock_mutex_owned_cancellable, sleep_cancellable, StrmDirLockManager,
};
use super::overlay::StagedTreeOverlay;
use super::pool::ResolvedReadPool;
use super::tree_pull::TreeRebuildOutcome;
use super::{
    ActiveJobGuard, ApprovalBatchInFlightError, ApprovalBatchNotFoundError, SyncCoordinator,
};
use crate::job_control::JobControl;
use crate::metadata::*;
use crate::metadata_transfer::{
    CancelOnDrop, MetaDownloadItem, MetaDownloadOptions, MetaReadPool, MetaUploadItem,
    MetadataTransferPipeline, UploadPreloadBudget,
};
use crate::models::*;
use crate::strm::*;
use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

pub(super) const META_STAGE_DIR_PREFIX: &str = ".strmflow_stage_";

fn compact_meta_stage_dir_name() -> String {
    format!(
        "{}{}",
        META_STAGE_DIR_PREFIX,
        crate::path_utils::compact_temp_token()
    )
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StrmArtifactCleanupReport {
    pub removed_stage_dirs: usize,
    pub removed_tmp_files: usize,
}

/// Deduplicates and prunes nested STRM root paths so ancestor roots subsume descendants.
fn resolve_best_effort_strm_root(path: &Path) -> PathBuf {
    if let Ok(canon) = crate::path_utils::canonicalize_clean(path) {
        return canon;
    }
    let mut cur = path;
    let mut tail = Vec::new();
    while let Some(name) = cur.file_name() {
        tail.push(name.to_os_string());
        match cur.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => {
                if let Ok(canon) = crate::path_utils::canonicalize_clean(parent) {
                    let mut out = canon;
                    for seg in tail.into_iter().rev() {
                        out.push(seg);
                    }
                    return out;
                }
                cur = parent;
            }
            _ => break,
        }
    }
    path.to_path_buf()
}

fn dedupe_and_prune_strm_roots(candidates: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut keyed: Vec<(String, PathBuf)> = candidates
        .into_iter()
        .filter_map(|path| {
            let resolved = resolve_best_effort_strm_root(&path);
            let key = SyncCoordinator::normalize_strm_dir_key(&resolved);
            if key.is_empty() {
                None
            } else {
                Some((key, path))
            }
        })
        .collect();
    keyed.sort_by(|(ka, _), (kb, _)| ka.len().cmp(&kb.len()).then_with(|| ka.cmp(kb)));

    let mut kept_keys: Vec<String> = Vec::with_capacity(keyed.len());
    let mut kept_paths: Vec<PathBuf> = Vec::with_capacity(keyed.len());
    for (key, path) in keyed {
        if !kept_keys
            .iter()
            .any(|ancestor| StrmDirLockManager::paths_overlap(ancestor, &key))
        {
            kept_keys.push(key);
            kept_paths.push(path);
        }
    }
    kept_paths
}

/// Collects deduplicated, non-nested STRM root directories configured across sync tasks,
/// including `folder_mappings[*].strm_sub_dir` overrides.
pub fn collect_task_strm_roots(tasks: &[SyncTask]) -> Vec<PathBuf> {
    let mut raw_roots = Vec::new();
    for task in tasks {
        raw_roots.extend(SyncCoordinator::collect_task_strm_roots(task));
    }
    dedupe_and_prune_strm_roots(raw_roots)
}

fn cleanup_single_strm_root(root: &Path, ctrl: Option<&JobControl>) -> StrmArtifactCleanupReport {
    let mut report = StrmArtifactCleanupReport::default();
    if ctrl.is_some_and(JobControl::is_cancelled) {
        return report;
    }
    let Ok(canon) = crate::path_utils::canonicalize_clean(root) else {
        return report;
    };
    let io_canon = crate::path_utils::to_windows_io_path(&canon);
    if !io_canon.is_dir() {
        return report;
    }
    let mut iter = walkdir::WalkDir::new(io_canon.as_ref())
        .follow_links(false)
        .into_iter();
    while let Some(entry_res) = iter.next() {
        if ctrl.is_some_and(JobControl::is_cancelled) {
            break;
        }
        let entry = match entry_res {
            Ok(e) => e,
            Err(err) => {
                tracing::warn!(
                    root = %canon.display(),
                    error = %err,
                    "Failed to traverse STRM root during startup artifact cleanup"
                );
                continue;
            }
        };
        if entry.depth() == 0 {
            continue;
        }
        let fname = entry.file_name().to_string_lossy();
        let ftype = entry.file_type();
        if ftype.is_dir() && fname.starts_with(META_STAGE_DIR_PREFIX) {
            match std::fs::remove_dir_all(crate::path_utils::to_windows_io_path(entry.path())) {
                Ok(()) => report.removed_stage_dirs += 1,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    tracing::warn!(
                        path = %entry.path().display(),
                        error = %err,
                        "Failed to remove orphaned metadata stage directory on startup"
                    );
                }
            }
            iter.skip_current_dir();
            continue;
        }
        let is_atomic_tmp = fname.starts_with(crate::path_utils::ATOMIC_TMP_FILE_PREFIX)
            || fname.starts_with(crate::path_utils::LEGACY_ATOMIC_TMP_FILE_PREFIX);
        if ftype.is_file()
            && is_atomic_tmp
            && fname.ends_with(crate::path_utils::ATOMIC_TMP_FILE_SUFFIX)
        {
            match std::fs::remove_file(crate::path_utils::to_windows_io_path(entry.path())) {
                Ok(()) => report.removed_tmp_files += 1,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    tracing::warn!(
                        path = %entry.path().display(),
                        error = %err,
                        "Failed to remove orphaned atomic temp file on startup"
                    );
                }
            }
        }
    }
    report
}

/// Best-effort startup cleanup for orphaned `.strmflow_stage_*` directories and
/// `.strmflow_meta_*.tmp` sibling files left behind under configured STRM roots.
pub fn cleanup_orphaned_strm_artifacts(roots: &[PathBuf]) -> StrmArtifactCleanupReport {
    let mut report = StrmArtifactCleanupReport::default();
    for root in dedupe_and_prune_strm_roots(roots.to_vec()) {
        let sub = cleanup_single_strm_root(&root, None);
        report.removed_stage_dirs += sub.removed_stage_dirs;
        report.removed_tmp_files += sub.removed_tmp_files;
    }
    report
}

impl SyncCoordinator {
    /// Cleans orphaned STRM artifacts per root while holding that root's `strm_dir_locks`
    /// guard so cleanup never races with active sync temp files.
    pub async fn cleanup_orphaned_strm_artifacts_locked(
        &self,
        roots: &[PathBuf],
        ctrl: Option<Arc<JobControl>>,
    ) -> StrmArtifactCleanupReport {
        let mut report = StrmArtifactCleanupReport::default();
        for root in roots {
            if self.is_shutting_down() || ctrl.as_ref().is_some_and(|c| c.is_cancelled()) {
                break;
            }
            let guard = match self
                .lock_for_strm_dirs_cancellable(std::slice::from_ref(root), ctrl.as_deref())
                .await
            {
                Ok(guard) => guard,
                Err(_) => break,
            };
            let root_owned = root.clone();
            let ctrl_bg = ctrl.clone();
            match tokio::task::spawn_blocking(move || {
                cleanup_single_strm_root(&root_owned, ctrl_bg.as_deref())
            })
            .await
            {
                Ok(sub) => {
                    report.removed_stage_dirs += sub.removed_stage_dirs;
                    report.removed_tmp_files += sub.removed_tmp_files;
                }
                Err(err) => {
                    tracing::warn!(
                        root = %root.display(),
                        error = %err,
                        "Background startup STRM artifact cleanup task failed"
                    );
                }
            }
            drop(guard);
        }
        report
    }

    /// Spawns a tracked background startup task to resolve task STRM roots and clean orphaned
    /// staging directories and atomic temp files without blocking HTTP server startup.
    pub fn spawn_startup_strm_artifact_cleanup(&self, tasks: Vec<SyncTask>) -> bool {
        if tasks.is_empty() {
            return false;
        }
        let coord = self.clone();
        self.spawn_background_task(async move {
            let shutdown_ctrl = coord.shutdown_linked_control();
            if shutdown_ctrl.control().is_cancelled() {
                return;
            }
            let roots =
                match tokio::task::spawn_blocking(move || collect_task_strm_roots(&tasks)).await {
                    Ok(roots) => roots,
                    Err(err) => {
                        tracing::warn!(
                            error = %err,
                            "Failed to resolve task STRM roots for background startup cleanup"
                        );
                        return;
                    }
                };
            if roots.is_empty() {
                return;
            }
            let report = coord
                .cleanup_orphaned_strm_artifacts_locked(&roots, Some(shutdown_ctrl.control_arc()))
                .await;
            if report.removed_stage_dirs > 0 || report.removed_tmp_files > 0 {
                tracing::info!(
                    stage_dirs = report.removed_stage_dirs,
                    tmp_files = report.removed_tmp_files,
                    "Completed background startup STRM artifact cleanup"
                );
            }
        })
    }
}

pub(super) struct StagedMetaDownloadReq<'a> {
    pub(super) stage_parent: &'a Path,
    pub(super) lock_roots: Option<&'a [PathBuf]>,
    pub(super) drive_id: &'a str,
    pub(super) read_pool: &'a ResolvedReadPool,
    pub(super) num_threads: usize,
    pub(super) meta_download_cap: usize,
    pub(super) job_id: Option<&'a str>,
    pub(super) task_ctrl: Option<&'a Arc<JobControl>>,
}

pub(super) struct StageCloudMetaItemReq<'a> {
    pub(super) task: &'a SyncTask,
    pub(super) node: &'a CloudNode,
    pub(super) full_cp: &'a str,
    pub(super) rel_path: &'a str,
    pub(super) strm_root: &'a Path,
    pub(super) upload_exts: &'a HashSet<String>,
    pub(super) planned_delete_files: &'a [PathBuf],
    pub(super) planned_delete_folders: &'a [PathBuf],
    pub(super) planned_delete_strms: &'a [PathBuf],
    pub(super) dry_run: bool,
}

fn remove_stage_dir_with_retry(dir: &Path) {
    let io_dir = crate::path_utils::to_windows_io_path(dir);
    // On Unix (ENOTEMPTY) or Windows (ERROR_SHARING_VIOLATION), aborted child tasks
    // may still be closing or unlinking files in spawn_blocking. Retry briefly off
    // the Tokio worker thread until handles are released.
    for attempt in 0..10u32 {
        match std::fs::remove_dir_all(io_dir.as_ref()) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) if attempt < 9 => {
                let delay_ms = (5u64 << attempt.min(5)).min(50);
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            }
            Err(e) => {
                tracing::warn!(
                    path = %dir.display(),
                    error = %e,
                    "Failed to remove metadata staging directory after retries"
                );
                return;
            }
        }
    }
}

pub(super) struct StagedMetaMove {
    orig_idx: usize,
    staged_path: PathBuf,
    final_dst: PathBuf,
    rel_path: String,
    require_existing_parent: bool,
    event: DownstreamChangeEvent,
}

pub(super) struct StagedMetaDownloadBatch {
    stage_guard: Option<StageDirGuard>,
    orig_len: usize,
    ready_moves: Vec<StagedMetaMove>,
    pub(super) errors: Vec<String>,
    pub(super) was_cancelled: bool,
}

impl StagedMetaDownloadBatch {
    pub(super) async fn cleanup_async(&mut self) {
        if let Some(mut guard) = self.stage_guard.take() {
            guard.cleanup_async().await;
        }
    }

    /// Drops staged moves whose target parent directory was deleted concurrently while
    /// `strm_dir_locks` was released, and clears `require_existing_parent` on surviving moves so
    /// subsequent local deletes in the same commit phase (such as `clean_empty_folders`) do not
    /// prevent committing valid staged metadata.
    pub(super) async fn prune_concurrently_deleted_parents(&mut self) -> Result<()> {
        let needs_check = self
            .ready_moves
            .iter()
            .any(|item| item.require_existing_parent);
        if !needs_check {
            return Ok(());
        }
        let checks: Vec<(bool, Option<PathBuf>)> = self
            .ready_moves
            .iter()
            .map(|item| {
                (
                    item.require_existing_parent,
                    item.final_dst.parent().map(Path::to_path_buf),
                )
            })
            .collect();
        let keep_flags = tokio::task::spawn_blocking(move || {
            checks
                .into_iter()
                .map(|(require_existing, parent_opt)| {
                    if !require_existing {
                        return true;
                    }
                    parent_opt.is_none_or(|p| crate::path_utils::to_windows_io_path(&p).is_dir())
                })
                .collect::<Vec<bool>>()
        })
        .await
        .map_err(|e| anyhow!("检查暂存元数据目标父目录任务异常: {}", e))?;

        let mut kept = Vec::with_capacity(self.ready_moves.len());
        for (mut item, keep) in self.ready_moves.drain(..).zip(keep_flags) {
            if keep {
                item.require_existing_parent = false;
                kept.push(item);
            } else {
                tracing::info!(
                    dst = %item.final_dst.display(),
                    rel_path = %item.rel_path,
                    "Skipped committing staged metadata because target parent directory was deleted concurrently"
                );
            }
        }
        self.ready_moves = kept;
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn new_for_test(
        stage_dir: PathBuf,
        ready_moves: Vec<(usize, PathBuf, PathBuf, String, DownstreamChangeEvent)>,
    ) -> Self {
        let orig_len = ready_moves.len();
        let moves = ready_moves
            .into_iter()
            .map(
                |(orig_idx, staged_path, final_dst, rel_path, event)| StagedMetaMove {
                    orig_idx,
                    staged_path,
                    final_dst,
                    rel_path,
                    require_existing_parent: false,
                    event,
                },
            )
            .collect();
        Self {
            stage_guard: Some(StageDirGuard::new(stage_dir)),
            orig_len,
            ready_moves: moves,
            errors: Vec::new(),
            was_cancelled: false,
        }
    }
}

fn is_doomed_by_paired_strm_gc(
    dst: &Path,
    planned_delete_strms: &[PathBuf],
    protect_subs: bool,
) -> bool {
    if planned_delete_strms.is_empty() {
        return false;
    }
    let (Some(dst_parent), Some(dst_fname)) =
        (dst.parent(), dst.file_name().and_then(|name| name.to_str()))
    else {
        return false;
    };
    if protect_subs && is_subtitle_file(dst_fname) {
        return false;
    }
    planned_delete_strms.iter().any(|strm_path| {
        let Some(strm_parent) = strm_path.parent() else {
            return false;
        };
        if !crate::path_utils::path_eq(dst_parent, strm_parent) {
            return false;
        }
        strm_path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| is_paired_to_stem(dst_fname, stem))
    })
}

pub(super) struct StageDirGuard {
    dir: Option<PathBuf>,
}

impl StageDirGuard {
    pub(super) fn new(dir: PathBuf) -> Self {
        Self { dir: Some(dir) }
    }

    async fn cleanup_async(&mut self) {
        if let Some(dir) = self.dir.take() {
            let _ = tokio::task::spawn_blocking(move || remove_stage_dir_with_retry(&dir)).await;
        }
    }
}

impl Drop for StageDirGuard {
    fn drop(&mut self) {
        if let Some(dir) = self.dir.take() {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn_blocking(move || remove_stage_dir_with_retry(&dir));
            } else {
                remove_stage_dir_with_retry(&dir);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StagedMoveOutcome {
    Moved,
    SkippedDeletedParent,
}

fn move_staged_file(
    src: &Path,
    dst: &Path,
    require_existing_parent: bool,
    ctrl: Option<&JobControl>,
) -> Result<StagedMoveOutcome> {
    if ctrl.is_some_and(JobControl::is_cancelled) {
        bail!("任务已取消");
    }
    if let Some(parent) = dst.parent() {
        if require_existing_parent {
            let io_parent = crate::path_utils::to_windows_io_path(parent);
            if !io_parent.is_dir() {
                return Ok(StagedMoveOutcome::SkippedDeletedParent);
            }
        } else {
            crate::path_utils::create_dir_all_inheriting_perms(parent)?;
        }
        crate::path_utils::sync_file_path_perms_from_parent(src, parent);
    }
    let io_src = crate::path_utils::to_windows_io_path(src);
    let io_dst = crate::path_utils::to_windows_io_path(dst);
    match std::fs::rename(io_src.as_ref(), io_dst.as_ref()) {
        Ok(()) => Ok(StagedMoveOutcome::Moved),
        Err(_) => {
            // Re-check before falling back to `atomic_copy_file` (which creates missing parents)
            // so a parent directory deleted concurrently between the initial check and rename is
            // never recreated.
            if require_existing_parent
                && dst
                    .parent()
                    .is_some_and(|p| !crate::path_utils::to_windows_io_path(p).is_dir())
            {
                return Ok(StagedMoveOutcome::SkippedDeletedParent);
            }
            crate::metadata_transfer::atomic_copy_file(src, dst, ctrl)?;
            let _ = std::fs::remove_file(io_src.as_ref());
            Ok(StagedMoveOutcome::Moved)
        }
    }
}

#[cfg(test)]
pub(super) struct FullSyncLockedReq<'a> {
    pub(super) task_id: &'a str,
    pub(super) mode: SyncTriggerMode,
    pub(super) refresh_cloud_tree_first: bool,
    pub(super) dry_run: bool,
    pub(super) duplicate_policy: DuplicateStrmPolicy,
    pub(super) mode_override: Option<&'a str>,
    pub(super) skip_empty_history: bool,
}

struct FullSyncCoreArgs<'a> {
    task_id: &'a str,
    mode: SyncTriggerMode,
    refresh_cloud_tree_first: bool,
    dry_run: bool,
    duplicate_policy: DuplicateStrmPolicy,
    mode_override: Option<&'a str>,
    skip_empty_history: bool,
    existing_job: Option<(String, Arc<JobControl>)>,
}

pub(super) struct PendingMetaDl {
    pub(super) node: CloudNode,
    pub(super) full_cp: String,
    pub(super) rel_path: String,
    pub(super) dst: PathBuf,
    pub(super) local_mount_root: String,
    pub(super) use_local_mount: bool,
    pub(super) is_overwrite: bool,
    pub(super) require_existing_parent: bool,
}

pub(super) struct MetaDownloadBatchOutcome {
    pub(super) was_cancelled: bool,
    pub(super) downloaded: usize,
    pub(super) events: Vec<Option<DownstreamChangeEvent>>,
    pub(super) errors: Vec<String>,
}

#[derive(Default)]
struct ApprovalLiveSnapshot {
    expected_strm_keys: HashSet<String>,
    expected_strm_paths: Vec<PathBuf>,
    expected_meta_keys: HashSet<String>,
}

impl ApprovalLiveSnapshot {
    fn normalize_path_key(path: &Path) -> String {
        #[allow(unused_mut)]
        let mut key = SyncCoordinator::normalize_strm_dir_key(path);
        #[cfg(target_os = "macos")]
        {
            key = key.to_lowercase();
        }
        key
    }

    fn insert_expected_strm(&mut self, path: PathBuf) {
        let key = Self::normalize_path_key(&path);
        if !key.is_empty() && self.expected_strm_keys.insert(key) {
            self.expected_strm_paths.push(path.clone());
        }
        if let Ok(canon) = crate::path_utils::canonicalize_clean(&path) {
            let canon_key = Self::normalize_path_key(&canon);
            if !canon_key.is_empty() && self.expected_strm_keys.insert(canon_key) {
                self.expected_strm_paths.push(canon);
            }
        }
    }

    fn insert_expected_meta(&mut self, path: PathBuf) {
        let key = Self::normalize_path_key(&path);
        if !key.is_empty() {
            self.expected_meta_keys.insert(key);
        }
        if let Ok(canon) = crate::path_utils::canonicalize_clean(&path) {
            let canon_key = Self::normalize_path_key(&canon);
            if !canon_key.is_empty() {
                self.expected_meta_keys.insert(canon_key);
            }
        }
    }

    fn is_strm_expected(&self, raw: &Path, canonical: &Path) -> bool {
        self.expected_strm_keys
            .contains(&Self::normalize_path_key(raw))
            || self
                .expected_strm_keys
                .contains(&Self::normalize_path_key(canonical))
    }

    fn is_meta_expected(&self, raw: &Path, canonical: &Path) -> bool {
        self.expected_meta_keys
            .contains(&Self::normalize_path_key(raw))
            || self
                .expected_meta_keys
                .contains(&Self::normalize_path_key(canonical))
    }

    fn folder_has_expected_media(&self, raw: &Path, canonical: &Path) -> bool {
        self.expected_strm_paths.iter().any(|exp| {
            crate::path_utils::path_eq_or_starts_with(exp, raw)
                || crate::path_utils::path_eq_or_starts_with(exp, canonical)
        })
    }
}

struct ApprovalDeleteContext {
    batch_id: String,
    effective_roots: Vec<PathBuf>,
    delete_folder_paths: Vec<String>,
    delete_strm_paths: Vec<String>,
    delete_meta_paths: Vec<String>,
    meta_exts: HashSet<String>,
    protect_subs: bool,
    enable_orphan_gc: bool,
    clean_empty_folders: bool,
    direct_folder_delete_fastpath: bool,
    live_snapshot: Option<ApprovalLiveSnapshot>,
}

fn is_emby_default_root_approval_batch(batch: &PendingApprovalBatch) -> bool {
    batch.kind == ApprovalBatchKind::DeleteCircuitBreaker
        && batch.task_id == super::emby_delete::EMBY_DEFAULT_ROOT_TASK_ID
        && batch
            .reason
            .starts_with(crate::db::EMBY_DELETE_APPROVAL_REASON_PREFIX)
}

fn resolve_default_strm_output_roots(cfg: &AppConfig) -> Result<Vec<PathBuf>> {
    let raw = cfg.strm_defaults.default_strm_output_root.trim();
    if raw.is_empty() {
        bail!("全局默认 STRM 根目录未配置，已拒绝执行挂起删除批次");
    }
    let raw_path = PathBuf::from(raw);
    let mut roots = vec![raw_path.clone()];
    if let Ok(canon) = crate::path_utils::canonicalize_clean(&raw_path) {
        if !crate::path_utils::path_eq(&raw_path, &canon) {
            roots.push(canon);
        }
    }
    Ok(roots)
}

fn normalized_strm_root_keys(roots: &[PathBuf]) -> std::collections::BTreeSet<String> {
    roots
        .iter()
        .map(|r| SyncCoordinator::normalize_strm_dir_key(r))
        .filter(|k| !k.is_empty())
        .collect()
}

fn inspect_approval_target(
    batch_id: &str,
    path: &Path,
    kind_label: &str,
) -> Result<Option<(std::fs::Metadata, PathBuf)>> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => bail!(
            "读取挂起批准批次 '{}' 的{}元数据失败 ({}): {}",
            batch_id,
            kind_label,
            path.display(),
            e
        ),
    };
    if meta.file_type().is_symlink() {
        return Ok(None);
    }
    let canonical = match crate::path_utils::canonicalize_clean(path) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => bail!(
            "解析挂起批准批次 '{}' 的{}规范路径失败 ({}): {}",
            batch_id,
            kind_label,
            path.display(),
            e
        ),
    };
    Ok(Some((meta, canonical)))
}

#[derive(Default)]
struct ApprovalDeleteOutcome {
    strm_deleted: usize,
    meta_deleted_or_gc: usize,
    folders_fast_deleted: usize,
    sample_actions: Vec<String>,
}

fn resolve_matching_root<'a>(
    path: &Path,
    effective_roots: &'a [PathBuf],
    canonical_roots: &'a [PathBuf],
) -> Option<&'a Path> {
    effective_roots
        .iter()
        .filter(|r| !r.as_os_str().is_empty() && crate::path_utils::path_eq_or_starts_with(path, r))
        .max_by_key(|r| r.as_os_str().len())
        .map(PathBuf::as_path)
        .or_else(|| {
            canonical_roots
                .iter()
                .filter(|r| crate::path_utils::path_eq_or_starts_with(path, r))
                .max_by_key(|r| r.as_os_str().len())
                .map(PathBuf::as_path)
        })
}

fn format_approval_rel_label(
    path: &Path,
    effective_roots: &[PathBuf],
    canonical_roots: &[PathBuf],
) -> String {
    let rel = resolve_matching_root(path, effective_roots, canonical_roots)
        .and_then(|root| path.strip_prefix(root).ok())
        .unwrap_or(path);
    rel.to_string_lossy().replace('\\', "/")
}

struct ApprovalCloudSubtree {
    strm_root: PathBuf,
    items: Vec<(CloudNode, String)>,
}

fn preload_approval_cloud_subtrees(
    db: &crate::db::BlockingReadDb,
    task: &SyncTask,
) -> Result<Vec<ApprovalCloudSubtree>> {
    let drive = db.get_drive(&task.drive_id)?.ok_or_else(|| {
        anyhow!(
            "关联同步任务 '{}' 绑定的网盘 '{}' 不存在，已拒绝执行挂起删除批次",
            task.name,
            task.drive_id
        )
    })?;
    if drive.total_nodes == 0 {
        bail!(
            "网盘 '{}' 本地尚未建立目录树，已拒绝执行挂起删除批次，请先执行全量拉取目录树",
            drive.drive_name
        );
    }
    let mappings = task.effective_mappings();
    if mappings.is_empty() {
        bail!(
            "关联同步任务 '{}' 未配置有效的云端映射目录，已拒绝执行挂起删除批次",
            task.name
        );
    }
    let base_strm_root = PathBuf::from(&task.strm_output_dir);
    let mut subtrees = Vec::with_capacity(mappings.len());
    for mapping in mappings {
        let m_strm_root =
            SyncCoordinator::resolve_mapping_strm_root(&base_strm_root, &mapping.strm_sub_dir);
        let root_id = if !mapping.cloud_folder_id.trim().is_empty() {
            mapping.cloud_folder_id.trim().to_string()
        } else {
            db.find_folder_id_by_path(&task.drive_id, &mapping.cloud_path)?
                .ok_or_else(|| {
                    anyhow!(
                        "网盘 '{}' 中未找到映射目录 '{}'，已拒绝执行挂起删除批次",
                        drive.drive_name,
                        mapping.cloud_path
                    )
                })?
        };
        let items = db.list_subtree_files_with_rel_path(&task.drive_id, &root_id)?;
        subtrees.push(ApprovalCloudSubtree {
            strm_root: m_strm_root,
            items,
        });
    }
    Ok(subtrees)
}

fn build_approval_live_snapshot_from_cloud(
    task: &SyncTask,
    subtrees: Vec<ApprovalCloudSubtree>,
) -> Result<ApprovalLiveSnapshot> {
    let strm_exts = parse_ext_set(&task.strm_exts);
    let meta_exts = parse_ext_set(&task.meta_exts);
    let exclude_kws = parse_keywords(&task.exclude_keywords);
    let min_bytes = (task.min_video_size_mb as i64).saturating_mul(1024 * 1024);
    let mut snapshot = ApprovalLiveSnapshot::default();

    for ApprovalCloudSubtree {
        strm_root: m_strm_root,
        items,
    } in subtrees
    {
        let mut validator = ScopedRootValidator::new(&m_strm_root).map_err(|e| {
            anyhow!(
                "初始化 STRM 输出目录校验器失败 ({}): {}",
                m_strm_root.display(),
                e
            )
        })?;
        for (node, rel_path) in items {
            if node.is_dir
                || is_excluded_by_keywords(&rel_path, &exclude_kws)
                || (task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&rel_path))
            {
                continue;
            }
            let ext = file_ext_lower(&node.name);
            if strm_exts.contains(&ext) {
                if node.size > 0 && node.size < min_bytes {
                    continue;
                }
                if let Ok(sp) = validator.target_strm_path(&rel_path) {
                    snapshot.insert_expected_strm(sp);
                }
            } else if meta_exts.contains(&ext) {
                if let Ok(mp) = SyncCoordinator::join_rel(&m_strm_root, &rel_path) {
                    snapshot.insert_expected_meta(mp);
                }
            }
        }
    }
    Ok(snapshot)
}

fn build_approval_live_snapshot_from_local(
    task: &SyncTask,
    job_ctrl: &JobControl,
) -> Result<ApprovalLiveSnapshot> {
    let mappings = task.effective_mappings();
    if mappings.is_empty() {
        bail!(
            "纯本地同步任务 '{}' 未配置有效的映射目录，已拒绝执行挂起删除批次",
            task.name
        );
    }
    let base_strm_root = PathBuf::from(&task.strm_output_dir);
    let strm_exts = parse_ext_set(&task.strm_exts);
    let meta_exts = parse_ext_set(&task.meta_exts);
    let exclude_kws = parse_keywords(&task.exclude_keywords);
    let min_bytes = (task.min_video_size_mb as i64).saturating_mul(1024 * 1024);
    let mut snapshot = ApprovalLiveSnapshot::default();

    for mapping in mappings {
        if job_ctrl.is_cancelled() {
            bail!("任务已取消");
        }
        let mount_root_str = SyncCoordinator::resolve_mapping_mount_root(task, "", &mapping);
        if mount_root_str.is_empty() {
            bail!(
                "纯本地同步任务 '{}' 未配置有效的本地挂载目录，已拒绝执行挂起删除批次",
                task.name
            );
        }
        let mount_root = PathBuf::from(&mount_root_str);
        if !mount_root.is_dir() {
            bail!(
                "本地挂载目录 '{}' 不存在或不可访问，已拒绝执行挂起删除批次",
                mount_root.display()
            );
        }
        let m_strm_root =
            SyncCoordinator::resolve_mapping_strm_root(&base_strm_root, &mapping.strm_sub_dir);
        let mut validator = ScopedRootValidator::new(&m_strm_root).map_err(|e| {
            anyhow!(
                "初始化 STRM 输出目录校验器失败 ({}): {}",
                m_strm_root.display(),
                e
            )
        })?;
        for entry_res in walkdir::WalkDir::new(&mount_root) {
            if job_ctrl.is_cancelled() {
                bail!("任务已取消");
            }
            let entry = entry_res.map_err(|e| {
                anyhow!(
                    "扫描本地挂载目录 '{}' 时发生 I/O 错误，已拒绝执行挂起删除批次: {}",
                    mount_root.display(),
                    e
                )
            })?;
            if !entry.file_type().is_file() {
                continue;
            }
            let Ok(rel_os) = entry.path().strip_prefix(&mount_root) else {
                continue;
            };
            let rel_path = rel_os.to_string_lossy().replace('\\', "/");
            if is_excluded_by_keywords(&rel_path, &exclude_kws)
                || (task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&rel_path))
            {
                continue;
            }
            let fname = entry.file_name().to_string_lossy();
            let ext = file_ext_lower(&fname);
            let fsize = entry
                .metadata()
                .map_err(|e| {
                    anyhow!(
                        "读取本地挂载文件元数据失败 ({})，已拒绝执行挂起删除批次: {}",
                        entry.path().display(),
                        e
                    )
                })?
                .len() as i64;
            if strm_exts.contains(&ext) {
                if fsize > 0 && fsize < min_bytes {
                    continue;
                }
                if let Ok(sp) = validator.target_strm_path(&rel_path) {
                    snapshot.insert_expected_strm(sp);
                }
            } else if meta_exts.contains(&ext) {
                if let Ok(mp) = SyncCoordinator::join_rel(&m_strm_root, &rel_path) {
                    snapshot.insert_expected_meta(mp);
                }
            }
        }
    }
    Ok(snapshot)
}

fn execute_approval_folder_deletes(
    ctx: &ApprovalDeleteContext,
    canonical_roots: &[PathBuf],
    outcome: &mut ApprovalDeleteOutcome,
) -> Result<()> {
    for fp in &ctx.delete_folder_paths {
        let p = PathBuf::from(fp);
        let Some((meta, canonical_p)) = inspect_approval_target(&ctx.batch_id, &p, "目录")?
        else {
            continue;
        };
        let Some(canon_root) = canonical_roots
            .iter()
            .filter(|r| crate::path_utils::path_strictly_within(&canonical_p, r))
            .max_by_key(|r| r.as_os_str().len())
        else {
            continue;
        };
        if !meta.is_dir() {
            bail!(
                "挂起批准批次 '{}' 的待删目录路径不是目录 ({})",
                ctx.batch_id,
                canonical_p.display()
            );
        }
        if ctx
            .live_snapshot
            .as_ref()
            .is_some_and(|snap| snap.folder_has_expected_media(&p, &canonical_p))
        {
            if outcome.sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
                outcome.sample_actions.push(format!(
                    "[跳过已恢复目录] {}",
                    format_approval_rel_label(&canonical_p, &ctx.effective_roots, canonical_roots)
                ));
            }
            continue;
        }
        let r = smart_delete_local_folder_subtree(
            canon_root,
            &canonical_p,
            &ctx.meta_exts,
            ctx.protect_subs,
            ctx.direct_folder_delete_fastpath,
            false,
        )?;
        outcome.strm_deleted += r.deleted_strm_count;
        outcome.meta_deleted_or_gc += r.deleted_meta_count;
        if r.used_direct_fastpath {
            outcome.folders_fast_deleted += 1;
        }
        if (r.deleted_strm_count > 0 || r.deleted_meta_count > 0 || r.used_direct_fastpath)
            && outcome.sample_actions.len() < super::MAX_SAMPLE_ACTIONS
        {
            outcome.sample_actions.push(format!(
                "[-目录] {} (-{} STRM{})",
                format_approval_rel_label(&canonical_p, &ctx.effective_roots, canonical_roots),
                r.deleted_strm_count,
                if r.deleted_meta_count > 0 {
                    format!(", -{} 元数据", r.deleted_meta_count)
                } else {
                    String::new()
                }
            ));
        }
    }
    Ok(())
}

fn execute_approval_strm_deletes(
    ctx: &ApprovalDeleteContext,
    canonical_roots: &[PathBuf],
    outcome: &mut ApprovalDeleteOutcome,
) -> Result<()> {
    let mut deleted_by_root: std::collections::HashMap<PathBuf, Vec<PathBuf>> =
        std::collections::HashMap::new();
    for sp_s in &ctx.delete_strm_paths {
        let sp = PathBuf::from(sp_s);
        let Some((_meta, canonical_sp)) = inspect_approval_target(&ctx.batch_id, &sp, "STRM")?
        else {
            continue;
        };
        let Some(canon_root) = canonical_roots
            .iter()
            .filter(|r| crate::path_utils::path_strictly_within(&canonical_sp, r))
            .max_by_key(|r| r.as_os_str().len())
        else {
            continue;
        };
        if ctx
            .live_snapshot
            .as_ref()
            .is_some_and(|snap| snap.is_strm_expected(&sp, &canonical_sp))
        {
            if outcome.sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
                outcome.sample_actions.push(format!(
                    "[跳过已恢复 STRM] {}",
                    format_approval_rel_label(&canonical_sp, &ctx.effective_roots, canonical_roots)
                ));
            }
            continue;
        }
        // Confined non-symlink non-file entries (e.g. a blocking directory) intentionally
        // fail in `remove_file` so the batch errors out and retains the pending approval row.
        std::fs::remove_file(&canonical_sp).map_err(|e| {
            anyhow!(
                "删除挂起批准批次 '{}' 的 STRM 文件失败 ({}): {}",
                ctx.batch_id,
                canonical_sp.display(),
                e
            )
        })?;
        outcome.strm_deleted += 1;
        if outcome.sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
            outcome.sample_actions.push(format!(
                "[-STRM] {}",
                format_approval_rel_label(&canonical_sp, &ctx.effective_roots, canonical_roots)
            ));
        }
        deleted_by_root
            .entry(canon_root.to_path_buf())
            .or_default()
            .push(canonical_sp);
    }
    if ctx.enable_orphan_gc {
        for (root, deleted_strms) in &deleted_by_root {
            if let Ok(gc) = gc_after_strms_deleted_batch(
                root,
                deleted_strms,
                ctx.protect_subs,
                ctx.clean_empty_folders,
                false,
            ) {
                outcome.meta_deleted_or_gc += gc.len();
                for g in &gc {
                    if outcome.sample_actions.len() >= super::MAX_SAMPLE_ACTIONS {
                        break;
                    }
                    outcome.sample_actions.push(format!(
                        "[-元数据] {}",
                        format_approval_rel_label(g, &ctx.effective_roots, canonical_roots)
                    ));
                }
            }
        }
    }
    Ok(())
}

fn execute_approval_meta_deletes(
    ctx: &ApprovalDeleteContext,
    canonical_roots: &[PathBuf],
    outcome: &mut ApprovalDeleteOutcome,
) -> Result<()> {
    for mp_s in &ctx.delete_meta_paths {
        let mp = PathBuf::from(mp_s);
        let Some((_meta, canonical_mp)) = inspect_approval_target(&ctx.batch_id, &mp, "元数据")?
        else {
            continue;
        };
        if !canonical_roots
            .iter()
            .any(|root| crate::path_utils::path_strictly_within(&canonical_mp, root))
        {
            continue;
        }
        if ctx
            .live_snapshot
            .as_ref()
            .is_some_and(|snap| snap.is_meta_expected(&mp, &canonical_mp))
        {
            if outcome.sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
                outcome.sample_actions.push(format!(
                    "[跳过已恢复元数据] {}",
                    format_approval_rel_label(&canonical_mp, &ctx.effective_roots, canonical_roots)
                ));
            }
            continue;
        }
        // Confined non-symlink non-file entries intentionally fail in `remove_file`
        // so obstructed deletes return Err and retain the pending approval row.
        std::fs::remove_file(&canonical_mp).map_err(|e| {
            anyhow!(
                "删除挂起批准批次 '{}' 的元数据文件失败 ({}): {}",
                ctx.batch_id,
                canonical_mp.display(),
                e
            )
        })?;
        outcome.meta_deleted_or_gc += 1;
        if outcome.sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
            outcome.sample_actions.push(format!(
                "[-元数据] {}",
                format_approval_rel_label(&canonical_mp, &ctx.effective_roots, canonical_roots)
            ));
        }
    }
    Ok(())
}

fn execute_approval_deletions_blocking(
    ctx: ApprovalDeleteContext,
) -> Result<ApprovalDeleteOutcome> {
    let canonical_roots: Vec<PathBuf> = ctx
        .effective_roots
        .iter()
        .filter(|r| !r.as_os_str().is_empty())
        .filter_map(|r| crate::path_utils::canonicalize_clean(r).ok())
        .filter(|r| r.is_dir())
        .collect();
    let mut outcome = ApprovalDeleteOutcome::default();
    execute_approval_folder_deletes(&ctx, &canonical_roots, &mut outcome)?;
    execute_approval_strm_deletes(&ctx, &canonical_roots, &mut outcome)?;
    execute_approval_meta_deletes(&ctx, &canonical_roots, &mut outcome)?;
    Ok(outcome)
}

impl SyncCoordinator {
    pub async fn run_task_full_sync(
        &self,
        task_id: &str,
        mode: SyncTriggerMode,
        refresh_cloud_tree_first: bool,
        dry_run: bool,
    ) -> Result<SyncExecutionStats> {
        self.run_task_full_sync_with_policy(
            task_id,
            mode,
            refresh_cloud_tree_first,
            dry_run,
            DuplicateStrmPolicy::Skip,
        )
        .await
    }

    pub async fn run_task_full_sync_with_policy(
        &self,
        task_id: &str,
        mode: SyncTriggerMode,
        refresh_cloud_tree_first: bool,
        dry_run: bool,
        duplicate_policy: DuplicateStrmPolicy,
    ) -> Result<SyncExecutionStats> {
        self.run_task_full_sync_with_policy_and_control(
            task_id,
            mode,
            refresh_cloud_tree_first,
            dry_run,
            duplicate_policy,
            None,
        )
        .await
    }

    pub async fn run_task_full_sync_with_policy_and_control(
        &self,
        task_id: &str,
        mode: SyncTriggerMode,
        refresh_cloud_tree_first: bool,
        dry_run: bool,
        duplicate_policy: DuplicateStrmPolicy,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<SyncExecutionStats> {
        let t0 = Instant::now();
        let mut task_job_guard = None;
        let run_result: Result<(SyncExecutionStats, bool)> = async {
            if parent_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
                bail!("任务已取消");
            }
            let task_meta = self
                .db
                .get_task(task_id)
                .await?
                .ok_or_else(|| anyhow!("同步任务 '{}' 不存在", task_id))?;
            let drive_id = task_meta.drive_id.clone();

            let friendly_action = if dry_run {
                "全量演练 (Dry-Run)"
            } else if mode == SyncTriggerMode::FullLocal {
                "本地挂载扫描"
            } else {
                "全量目录树同步"
            };
            let initial_phase = if !drive_id.is_empty() {
                "正在等待网盘操作队列释放..."
            } else {
                "正在准备扫描..."
            };
            let task_job = self.begin_job(
                "task_sync",
                &task_meta.id,
                &task_meta.name,
                friendly_action,
                initial_phase,
            );
            let ctrl = task_job.control();
            if let Some(p) = parent_ctrl {
                p.link_child(&ctrl);
            }
            let job_ctx = (task_job.id().to_string(), ctrl);
            // Keep the guard alive across metric recording because Drop cancels its JobControl.
            task_job_guard = Some(task_job);

            self.run_task_full_sync_core_unmetered(FullSyncCoreArgs {
                task_id,
                mode,
                refresh_cloud_tree_first,
                dry_run,
                duplicate_policy,
                mode_override: None,
                skip_empty_history: false,
                existing_job: Some(job_ctx),
            })
            .await
        }
        .await;

        let child_ctrl = task_job_guard.as_ref().map(|g| g.control());
        let effective_ctrl = child_ctrl.as_deref().or(parent_ctrl);
        record_full_sync_metrics(
            mode,
            dry_run,
            match &run_result {
                Ok((stats, was_cancelled)) => Ok((stats, *was_cancelled)),
                Err(err) => Err(err),
            },
            effective_ctrl,
            t0.elapsed().as_secs_f64(),
        );
        drop(task_job_guard);

        run_result.map(|(stats, _)| stats)
    }

    /// Spawns a sync task execution in the background and immediately returns a `job_id`.
    /// Prevents HTTP reverse-proxy timeouts (such as Cloudflare 100s 524) on long-running syncs.
    pub fn spawn_task_run(
        &self,
        task: &SyncTask,
        mode: SyncTriggerMode,
        refresh_cloud_tree_first: bool,
        dry_run: bool,
        duplicate_policy: DuplicateStrmPolicy,
    ) -> Result<TaskRunStartResponse> {
        let friendly_action = if dry_run {
            match mode {
                SyncTriggerMode::IncrementalApi | SyncTriggerMode::RealtimeWebhook => {
                    "增量演练 (Dry-Run)"
                }
                SyncTriggerMode::FullLocal => "本地扫描演练 (Dry-Run)",
                SyncTriggerMode::FullTree => "全量演练 (Dry-Run)",
            }
        } else {
            match mode {
                SyncTriggerMode::IncrementalApi | SyncTriggerMode::RealtimeWebhook => "增量同步",
                SyncTriggerMode::FullLocal => "本地挂载扫描",
                SyncTriggerMode::FullTree => "全量目录树同步",
            }
        };
        let initial_phase = if !task.drive_id.is_empty() {
            "正在等待网盘操作队列释放..."
        } else {
            "正在准备扫描..."
        };

        let Some(job_guard) = self.try_begin_unique_job(
            "task_sync",
            &task.id,
            &task.name,
            friendly_action,
            initial_phase,
        ) else {
            if self.is_shutting_down() {
                bail!("服务正在关闭，无法启动同步任务");
            }
            let existing_id = self
                .find_active_job_id("task_sync", &task.id)
                .unwrap_or_default();
            return Ok(TaskRunStartResponse {
                started: false,
                job_id: existing_id,
                message: format!("任务 '{}' 已有正在运行的后台同步任务", task.name),
            });
        };

        let job_id = job_guard.id().to_string();
        let coord = self.clone();
        let task_owned = task.clone();
        let job_id_bg = job_id.clone();

        let spawned = self.spawn_background_task(async move {
            let task_job_guard = job_guard;
            let ctrl = task_job_guard.control();
            let t0 = Instant::now();

            let outcome_res: Result<SyncExecutionStats> = match mode {
                SyncTriggerMode::IncrementalApi | SyncTriggerMode::RealtimeWebhook => {
                    coord.update_job_progress(&job_id_bg, "正在拉取云端增量变更...", 0, None);
                    match coord
                        .run_drive_incremental_sync(
                            &task_owned.drive_id,
                            "TaskIncremental",
                            dry_run,
                        )
                        .await
                    {
                        Ok(mut list) => {
                            let found = list
                                .iter()
                                .position(|r| r.task_id == task_owned.id)
                                .map(|i| list.remove(i))
                                .unwrap_or_else(|| SyncExecutionStats {
                                    task_id: task_owned.id.clone(),
                                    task_name: task_owned.name.clone(),
                                    mode: "incremental_api".into(),
                                    dry_run,
                                    sample_actions: vec!["网盘游标无新增变更".into()],
                                    ..Default::default()
                                });
                            Ok(found)
                        }
                        Err(e) => Err(e),
                    }
                }
                SyncTriggerMode::FullTree | SyncTriggerMode::FullLocal => {
                    let run_result = coord
                        .run_task_full_sync_core_unmetered(FullSyncCoreArgs {
                            task_id: &task_owned.id,
                            mode,
                            refresh_cloud_tree_first,
                            dry_run,
                            duplicate_policy,
                            mode_override: None,
                            skip_empty_history: false,
                            existing_job: Some((job_id_bg.clone(), Arc::clone(&ctrl))),
                        })
                        .await;

                    record_full_sync_metrics(
                        mode,
                        dry_run,
                        match &run_result {
                            Ok((stats, was_cancelled)) => Ok((stats, *was_cancelled)),
                            Err(err) => Err(err),
                        },
                        Some(ctrl.as_ref()),
                        t0.elapsed().as_secs_f64(),
                    );
                    run_result.map(|(stats, _)| stats)
                }
            };

            let outcome = match outcome_res {
                Ok(stats) => TaskRunJobOutcome {
                    job_id: job_id_bg.clone(),
                    task_id: task_owned.id.clone(),
                    task_name: task_owned.name.clone(),
                    status: "completed".to_string(),
                    stats: Some(stats),
                    error: None,
                    finished_at: Some(chrono::Utc::now()),
                },
                Err(err) => {
                    let msg = err.to_string();
                    coord.emit_log(
                        "ERROR",
                        "TaskSync",
                        format!("任务 '{}' 后台执行失败: {}", task_owned.name, msg),
                    );
                    TaskRunJobOutcome {
                        job_id: job_id_bg.clone(),
                        task_id: task_owned.id.clone(),
                        task_name: task_owned.name.clone(),
                        status: "failed".to_string(),
                        stats: None,
                        error: Some(msg),
                        finished_at: Some(chrono::Utc::now()),
                    }
                }
            };

            coord.record_task_run_outcome(outcome);
            drop(task_job_guard);
        });

        if !spawned {
            bail!("服务正在关闭，无法启动同步任务");
        }

        Ok(TaskRunStartResponse {
            started: true,
            job_id,
            message: format!(
                "已启动「{}」后台{}，可在顶部进度条查看实时进度或随时停止",
                task.name, friendly_action
            ),
        })
    }

    /// Kept for compatibility with unit tests.
    /// Acquires `drive_locks` only for SQLite/STRM mutations and dispatches downstream outside `drive_locks`.
    #[cfg(test)]
    pub(super) async fn run_task_full_sync_locked(
        &self,
        req: FullSyncLockedReq<'_>,
    ) -> Result<SyncExecutionStats> {
        self.run_task_full_sync_core(
            req.task_id,
            req.mode,
            req.refresh_cloud_tree_first,
            req.dry_run,
            req.duplicate_policy,
            req.mode_override,
            req.skip_empty_history,
            None,
        )
        .await
    }

    /// Full task sync orchestrator.
    /// Caller MUST NOT hold `drive_locks`.
    /// Runs mount checks, two-phase lockless tree refreshes, `PreTreeSyncCatchup`, Rclone barriers,
    /// and downstream Emby/webhook/broadcast dispatch OUTSIDE `drive_locks`, acquiring `drive_locks`
    /// ONLY for `run_task_full_sync_body_locked`.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn run_task_full_sync_core(
        &self,
        task_id: &str,
        mode: SyncTriggerMode,
        refresh_cloud_tree_first: bool,
        dry_run: bool,
        duplicate_policy: DuplicateStrmPolicy,
        mode_override: Option<&str>,
        skip_empty_history: bool,
        existing_job: Option<(String, Arc<JobControl>)>,
    ) -> Result<SyncExecutionStats> {
        let t0 = Instant::now();
        let existing_ctrl = existing_job.as_ref().map(|(_, ctrl)| Arc::clone(ctrl));
        let run_result = self
            .run_task_full_sync_core_unmetered(FullSyncCoreArgs {
                task_id,
                mode,
                refresh_cloud_tree_first,
                dry_run,
                duplicate_policy,
                mode_override,
                skip_empty_history,
                existing_job,
            })
            .await;

        record_full_sync_metrics(
            mode,
            dry_run,
            match &run_result {
                Ok((stats, was_cancelled)) => Ok((stats, *was_cancelled)),
                Err(err) => Err(err),
            },
            existing_ctrl.as_deref(),
            t0.elapsed().as_secs_f64(),
        );

        run_result.map(|(stats, _)| stats)
    }

    async fn run_task_full_sync_core_unmetered(
        &self,
        args: FullSyncCoreArgs<'_>,
    ) -> Result<(SyncExecutionStats, bool)> {
        let FullSyncCoreArgs {
            task_id,
            mode,
            refresh_cloud_tree_first,
            dry_run,
            duplicate_policy,
            mode_override,
            skip_empty_history,
            existing_job,
        } = args;
        let task = self
            .db
            .get_task(task_id)
            .await?
            .ok_or_else(|| anyhow!("同步任务 '{}' 不存在", task_id))?;

        let cfg = self.db.load_config()?;
        if !dry_run {
            self.ensure_task_mount_healthy(&task, &cfg).await?;
        }

        let friendly_action = if dry_run {
            "全量演练 (Dry-Run)"
        } else if mode == SyncTriggerMode::FullLocal {
            "本地挂载扫描"
        } else if mode_override == Some("TreeRebuildReconcile") {
            "建树并发对账"
        } else {
            "全量目录树同步"
        };
        let (_owned_task_job, task_job_id, task_ctrl) = if let Some((jid, ctrl)) = existing_job {
            (None, jid, ctrl)
        } else {
            let g = self.begin_job(
                "task_sync",
                &task.id,
                &task.name,
                friendly_action,
                "正在准备扫描...",
            );
            let jid = g.id().to_string();
            let ctrl = g.control();
            (Some(g), jid, ctrl)
        };

        let mut pre_sync_tree_notice: Option<String> = None;
        let mut deferred_tree_outcome: Option<TreeRebuildOutcome> = None;

        if mode == SyncTriggerMode::FullTree
            && refresh_cloud_tree_first
            && !task.drive_id.is_empty()
        {
            self.update_job_progress(
                &task_job_id,
                "正在并发刷新全量目录树...".to_string(),
                0,
                None,
            );
            let outcome = self
                .pull_drive_full_tree_two_phase_with_control(
                    &task.drive_id,
                    Some(&task_job_id),
                    false,
                    !dry_run,
                    false,
                    Some(&task_ctrl),
                )
                .await?
                .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;
            if !dry_run {
                deferred_tree_outcome = Some(outcome);
            }
        } else if mode == SyncTriggerMode::FullTree
            && !refresh_cloud_tree_first
            && !task.drive_id.is_empty()
            && mode_override != Some("TreeRebuildReconcile")
        {
            // Ensure local SQLite tree is fresh before reconciling.
            if let Ok(Some(drv)) = self.db.get_drive(&task.drive_id).await {
                if !dry_run {
                    if drv.total_nodes == 0 || drv.start_page_token.trim().is_empty() {
                        self.emit_log(
                            "WARN",
                            "TreeHealth",
                            format!(
                                "网盘 '{}' 缺少目录树或游标，树同步前自动执行全量拉取目录树...",
                                drv.drive_name
                            ),
                        );
                        self.update_job_progress(
                            &task_job_id,
                            "缺少本地目录树，正在并发拉取全量目录树...".to_string(),
                            0,
                            None,
                        );
                        let _ = self
                            .pull_drive_full_tree_two_phase_with_control(
                                &task.drive_id,
                                Some(&task_job_id),
                                false,
                                false,
                                false,
                                Some(&task_ctrl),
                            )
                            .await?
                            .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;
                    } else if let Err(e) = self
                        .run_drive_incremental_sync_with_job(
                            &task.drive_id,
                            "PreTreeSyncCatchup",
                            false,
                            Some(&task_job_id),
                            Some(&task_ctrl),
                        )
                        .await
                    {
                        let es = e.to_string();
                        if es.contains("INCREMENTAL_BACKLOG_OVERFLOW") {
                            self.emit_log(
                                "WARN",
                                "TreeHealth",
                                format!(
                                    "网盘 '{}' 待追平云端变更超过 20,000 条（{}），自动切换为多流并发重建目录树并推进游标...",
                                    drv.drive_name, es
                                ),
                            );
                            self.update_job_progress(
                                &task_job_id,
                                "待追平变更超 2 万条，切换为多流并发重建目录树...".to_string(),
                                0,
                                None,
                            );
                            let outcome = self
                                .pull_drive_full_tree_two_phase_with_control(
                                    &task.drive_id,
                                    Some(&task_job_id),
                                    false,
                                    true,
                                    false,
                                    Some(&task_ctrl),
                                )
                                .await?
                                .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;
                            deferred_tree_outcome = Some(outcome);
                        } else if es.contains("HTTP 400")
                            || es.contains("HTTP 410")
                            || es.contains("pageToken")
                        {
                            self.emit_log(
                                "WARN",
                                "TreeHealth",
                                format!(
                                    "网盘 '{}' 增量游标已失效 ({})，自动触发全量拉取目录树自愈...",
                                    drv.drive_name, es
                                ),
                            );
                            self.update_job_progress(
                                &task_job_id,
                                "游标已失效，正在并发拉取全量目录树自愈...".to_string(),
                                0,
                                None,
                            );
                            let outcome = self
                                .pull_drive_full_tree_two_phase_with_control(
                                    &task.drive_id,
                                    Some(&task_job_id),
                                    false,
                                    true,
                                    false,
                                    Some(&task_ctrl),
                                )
                                .await?
                                .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;
                            deferred_tree_outcome = Some(outcome);
                        } else {
                            self.emit_log(
                                "WARN",
                                "TreeHealth",
                                format!(
                                    "网盘 '{}' 树同步前置增量追平失败，将继续基于当前本地目录树对账: {}",
                                    drv.drive_name, es
                                ),
                            );
                        }
                    }
                } else if !drv.start_page_token.trim().is_empty() {
                    // Read-only staleness peek for Dry-Run without advancing cursor
                    let watch_aid = drv.effective_watch_account_id().to_string();
                    let primary_aid = drv.account_id.clone();
                    let peek_acc = self
                        .db
                        .run_blocking(move |db| {
                            Ok(db
                                .get_account(&watch_aid)
                                .ok()
                                .flatten()
                                .or_else(|| db.get_account(&primary_aid).ok().flatten()))
                        })
                        .await
                        .ok()
                        .flatten();
                    if let Some(acc) = peek_acc {
                        match self
                            .gdrive
                            .drive()
                            .fetch_incremental_changes_with_progress(
                                &acc,
                                &drv.drive_id,
                                drv.is_team_drive,
                                &drv.start_page_token,
                                Some(3),
                                |_, _| {},
                            )
                            .await
                        {
                            Ok((_, raw_pending)) if !raw_pending.is_empty() => {
                                pre_sync_tree_notice = Some(format!(
                                    "[目录树提示] 云端尚有 {} 条未追平变更；正式执行「树同步」前会自动先增量追平至最新",
                                    raw_pending.len()
                                ));
                            }
                            Err(e) if e.to_string().contains("INCREMENTAL_BACKLOG_OVERFLOW") => {
                                pre_sync_tree_notice = Some(
                                    "[目录树提示] 云端尚有超过 3,000 条未追平变更；正式执行「树同步」前会自动切换为多流并发重建目录树以快速追平".to_string()
                                );
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        if let Some(outcome) = deferred_tree_outcome {
            let sibling_tasks: Vec<SyncTask> = self
                .db
                .list_tasks()
                .await?
                .into_iter()
                .filter(|t| t.enabled && t.drive_id == task.drive_id && t.id != task.id)
                .collect();

            if !outcome.rclone_hints.is_empty() {
                let mut all_drive_tasks = Vec::with_capacity(sibling_tasks.len() + 1);
                all_drive_tasks.push(task.clone());
                all_drive_tasks.extend(sibling_tasks.iter().cloned());
                let need_sync_rclone = should_use_sync_rclone_barrier(&all_drive_tasks, &cfg);
                let notify_fut = self.dispatcher.notify_rclone(
                    &cfg.rclone_shared_mappings,
                    &cfg.rclone_targets,
                    &outcome.rclone_hints,
                    need_sync_rclone,
                );
                let rc_logs = tokio::select! {
                    biased;
                    _ = task_ctrl.cancelled() => bail!("任务已取消"),
                    logs = notify_fut => logs,
                };
                let did_rclone = !rc_logs.is_empty();
                for msg in rc_logs {
                    self.emit_log("INFO", "Rclone", msg);
                }
                if did_rclone && need_sync_rclone && cfg.server.rclone_wait_seconds > 0 {
                    sleep_cancellable(
                        Duration::from_secs(cfg.server.rclone_wait_seconds.min(120)),
                        Some(task_ctrl.as_ref()),
                    )
                    .await?;
                }
            }

            let mut all_siblings_healthy = true;
            let mut healthy_siblings = Vec::with_capacity(sibling_tasks.len());
            for sibling in sibling_tasks {
                if let Err(e) = self.ensure_task_mount_healthy(&sibling, &cfg).await {
                    all_siblings_healthy = false;
                    self.emit_log(
                        "ERROR",
                        "TreeRebuildReconcile",
                        format!("同盘任务 '{}' 建树并发对账失败: {}", sibling.name, e),
                    );
                } else {
                    healthy_siblings.push(sibling);
                }
            }

            let trigger_window_overlay: Option<StagedTreeOverlay> =
                if all_siblings_healthy && !outcome.deferred_window_changes.is_empty() {
                    let lock = self.lock_for_drive(&task.drive_id);
                    let _guard = lock_mutex_cancellable(&lock, Some(task_ctrl.as_ref())).await?;
                    let cur_token = self
                        .db
                        .get_drive(&task.drive_id)
                        .await?
                        .map(|d| d.start_page_token)
                        .unwrap_or_default();
                    if cur_token == outcome.token_before {
                        let preview_input = outcome.deferred_window_changes.clone();
                        let (overlay, _, _, _) = self
                            .db
                            .run_blocking(move |db| Self::stage_window_changes(&db, preview_input))
                            .await?;
                        Some(overlay)
                    } else {
                        None
                    }
                } else {
                    None
                };

            let drive_id = task.drive_id.clone();
            let (stats, pending_downstream, was_cancelled) = self
                .run_task_full_sync_body_unmetered(FullSyncBodyArgs {
                    task,
                    cfg: cfg.clone(),
                    mode,
                    dry_run,
                    duplicate_policy,
                    mode_override,
                    skip_empty_history,
                    existing_job: Some((task_job_id, task_ctrl.clone())),
                    pre_sync_tree_notice,
                    drive_lock_held: false,
                    window_overlay: trigger_window_overlay
                        .as_ref()
                        .map(|ov| (outcome.token_before.as_str(), ov)),
                })
                .await?;

            let mut all_downstream = Vec::new();
            if let Some(pd) = pending_downstream {
                all_downstream.push(pd);
            }

            if !was_cancelled {
                let trigger_ok = !has_retryable_apply_errors(&stats);
                let allow_window_commit = all_siblings_healthy && trigger_ok;
                let has_deferred = !outcome.deferred_window_changes.is_empty()
                    || outcome.pending_window_token.is_some();
                if !allow_window_commit && has_deferred {
                    self.emit_log(
                        "WARN",
                        "TreeRebuildReconcile",
                        format!(
                            "网盘 '{}' 建树窗口期存在任务失败或挂载校验异常，暂缓应用窗口变更与推进游标至 {}，待下轮增量自动补齐",
                            outcome.drive.drive_name,
                            outcome
                                .pending_window_token
                                .as_deref()
                                .unwrap_or(&outcome.token_before)
                        ),
                    );
                }
                let (_, mut sibling_downstream) = self
                    .reconcile_tree_rebuild_window_with_control(
                        &drive_id,
                        &outcome.drive.drive_name,
                        &outcome.token_before,
                        if allow_window_commit {
                            outcome.deferred_window_changes
                        } else {
                            Vec::new()
                        },
                        if allow_window_commit {
                            outcome.pending_window_token.as_deref()
                        } else {
                            None
                        },
                        healthy_siblings,
                        &cfg,
                        allow_window_commit,
                        Some(task_ctrl.as_ref()),
                    )
                    .await?;
                all_downstream.append(&mut sibling_downstream);
            }

            if !all_downstream.is_empty() {
                self.dispatch_pending_downstream(all_downstream).await;
            }

            return Ok((stats, was_cancelled));
        }

        let (stats, pending_downstream, was_cancelled) = self
            .run_task_full_sync_body_unmetered(FullSyncBodyArgs {
                task,
                cfg,
                mode,
                dry_run,
                duplicate_policy,
                mode_override,
                skip_empty_history,
                existing_job: Some((task_job_id, task_ctrl)),
                pre_sync_tree_notice,
                drive_lock_held: false,
                window_overlay: None,
            })
            .await?;

        if let Some(pd) = pending_downstream {
            self.dispatch_pending_downstream(vec![pd]).await;
        }

        Ok((stats, was_cancelled))
    }

    /// Caller MUST hold `self.lock_for_drive(&task.drive_id)` whenever `task.drive_id` is non-empty.
    /// Performs SQLite/local STRM/metadata reconciliation and returns any downstream notifications
    /// to be dispatched AFTER `drive_locks` is dropped.
    #[allow(clippy::too_many_arguments, dead_code)]
    pub(super) async fn run_task_full_sync_body_locked(
        &self,
        task: SyncTask,
        cfg: AppConfig,
        mode: SyncTriggerMode,
        dry_run: bool,
        duplicate_policy: DuplicateStrmPolicy,
        mode_override: Option<&str>,
        skip_empty_history: bool,
        existing_job: Option<(String, Arc<JobControl>)>,
        pre_sync_tree_notice: Option<String>,
    ) -> Result<(SyncExecutionStats, Option<PendingTaskDownstream>)> {
        self.run_task_full_sync_body_inner(
            task,
            cfg,
            mode,
            dry_run,
            duplicate_policy,
            mode_override,
            skip_empty_history,
            existing_job,
            pre_sync_tree_notice,
            true,
            None,
        )
        .await
    }

    /// Shared bounded concurrent SA-pooled metadata download runner used by both
    /// full sync and incremental sync (auto-adaptive streams, LocalMount limits,
    /// dynamic 429 concurrency backoff, optional job progress and cancellation).
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn run_concurrent_meta_downloads(
        &self,
        pending_meta_dls: Vec<PendingMetaDl>,
        drive_id: &str,
        read_pool: &ResolvedReadPool,
        num_threads: usize,
        meta_download_cap: usize,
        job_id: Option<&str>,
        task_ctrl: Option<&Arc<JobControl>>,
    ) -> MetaDownloadBatchOutcome {
        if pending_meta_dls.is_empty() {
            return MetaDownloadBatchOutcome {
                was_cancelled: false,
                downloaded: 0,
                events: Vec::new(),
                errors: Vec::new(),
            };
        }

        let unique_count = pending_meta_dls
            .iter()
            .map(|i| &i.dst)
            .collect::<HashSet<_>>()
            .len();
        let all_local_mount = pending_meta_dls.iter().all(|i| i.use_local_mount);
        let read_projects = crate::gdrive::count_distinct_projects(&read_pool.accounts);
        let is_auto_conc = num_threads == 0;
        let dl_conc = Self::resolve_meta_download_streams(
            num_threads,
            read_pool.accounts.len(),
            read_projects,
            meta_download_cap,
            all_local_mount,
            unique_count,
        );
        let mode_tag = if is_auto_conc { "自动" } else { "手动" };
        let acct_n = read_pool.accounts.len();
        if let Some(jid) = job_id {
            self.update_job_progress(
                jid,
                format!(
                    "正在拉取元数据 0/{}（{} {} 流 · 载体 {} 号）",
                    unique_count, mode_tag, dl_conc, acct_n
                ),
                0,
                Some(unique_count),
            );
        }

        let items: Vec<MetaDownloadItem> = pending_meta_dls
            .into_iter()
            .map(|item| {
                let dst_display = item.dst.to_string_lossy().to_string();
                MetaDownloadItem {
                    node: item.node,
                    full_cp: item.full_cp,
                    rel_path: item.rel_path,
                    dst: item.dst,
                    dst_display,
                    local_mount_root: item.local_mount_root,
                    use_local_mount: item.use_local_mount,
                    is_overwrite: item.is_overwrite,
                }
            })
            .collect();

        let pipe_read_pool = MetaReadPool {
            accounts: read_pool.accounts.clone(),
            pool_key: read_pool.pool_key.clone(),
            strategy: read_pool.strategy,
            cooldown_base_secs: read_pool.cooldown_base_secs,
        };
        let coord_rl = self.clone();
        let on_progress = job_id.map(|jid| {
            let coord_p = self.clone();
            let jid_owned = jid.to_string();
            Arc::new(move |done: usize, total: usize, cur_c: usize| {
                if done.is_multiple_of(10) || done == total {
                    coord_p.update_job_progress(
                        &jid_owned,
                        format!(
                            "正在并发拉取元数据 {}/{}（{} {} 并发 · {} 账号）",
                            done, total, mode_tag, cur_c, acct_n
                        ),
                        done,
                        Some(total),
                    );
                }
            }) as Arc<dyn Fn(usize, usize, usize) + Send + Sync>
        });

        let pipeline = MetadataTransferPipeline::new(self.gdrive.clone(), self.db.clone());
        let outcome = pipeline
            .download_batch(
                items,
                &pipe_read_pool,
                MetaDownloadOptions {
                    drive_id: drive_id.to_string(),
                    concurrency: dl_conc,
                    control: task_ctrl.cloned(),
                    stream_to_path: true,
                    local_mount_resolver: None,
                    on_rate_limit_backoff: Some(Arc::new(move |prev, next| {
                        coord_rl.emit_log(
                            "WARN",
                            "SyncMeta",
                            format!(
                                "元数据并发拉取检测到连续 429 限流，本轮自动降速：{} → {} 并发",
                                prev, next
                            ),
                        );
                    })),
                    on_progress,
                },
            )
            .await;

        MetaDownloadBatchOutcome {
            was_cancelled: outcome.was_cancelled,
            downloaded: outcome.downloaded,
            events: outcome.events,
            errors: outcome
                .errors
                .into_iter()
                .map(|(rel, err)| format!("{}: {}", rel, err))
                .collect(),
        }
    }

    /// Snapshots whether each pending download's target parent directory exists while
    /// `strm_dir_locks` is held so staged commits will not recreate folders deleted concurrently
    /// during unlocked network transfers.
    pub(super) async fn snapshot_pending_meta_dl_parents(
        pending_meta_dls: &mut [PendingMetaDl],
    ) -> Result<()> {
        if pending_meta_dls.is_empty() {
            return Ok(());
        }
        let parents: Vec<Option<PathBuf>> = pending_meta_dls
            .iter()
            .map(|item| item.dst.parent().map(Path::to_path_buf))
            .collect();
        let existing_flags = tokio::task::spawn_blocking(move || {
            parents
                .into_iter()
                .map(|parent_opt| {
                    parent_opt.is_some_and(|p| crate::path_utils::to_windows_io_path(&p).is_dir())
                })
                .collect::<Vec<bool>>()
        })
        .await
        .map_err(|e| anyhow!("检查元数据父目录状态任务异常: {}", e))?;
        for (item, exists) in pending_meta_dls.iter_mut().zip(existing_flags) {
            item.require_existing_parent = exists;
        }
        Ok(())
    }

    /// Downloads metadata files into a per-run same-filesystem staging directory outside
    /// `strm_dir_locks` without mutating any final target paths on disk.
    pub(super) async fn download_meta_to_stage(
        &self,
        pending_meta_dls: Vec<PendingMetaDl>,
        req: StagedMetaDownloadReq<'_>,
    ) -> StagedMetaDownloadBatch {
        let orig_len = pending_meta_dls.len();
        if orig_len == 0 {
            return StagedMetaDownloadBatch {
                stage_guard: None,
                orig_len: 0,
                ready_moves: Vec::new(),
                errors: Vec::new(),
                was_cancelled: false,
            };
        }

        let stage_parent = if !req.stage_parent.as_os_str().is_empty() {
            req.stage_parent.to_path_buf()
        } else {
            pending_meta_dls
                .first()
                .and_then(|item| item.dst.parent().map(Path::to_path_buf))
                .unwrap_or_else(std::env::temp_dir)
        };
        let stage_dir = stage_parent.join(compact_meta_stage_dir_name());
        if let Err(e) = crate::path_utils::create_dir_all_inheriting_perms_async(&stage_dir).await {
            return StagedMetaDownloadBatch {
                stage_guard: None,
                orig_len,
                ready_moves: Vec::new(),
                errors: vec![format!("创建元数据暂存目录失败: {}", e)],
                was_cancelled: false,
            };
        }
        let stage_guard = StageDirGuard::new(stage_dir.clone());
        let stage_ctrl = Arc::new(JobControl::new());
        if let Some(parent) = req.task_ctrl {
            parent.link_child(&stage_ctrl);
        }
        // Declare stage_cancel_guard after stage_guard so early drop cancels
        // stage_ctrl before StageDirGuard::drop runs.
        let mut stage_cancel_guard = CancelOnDrop::new(Arc::clone(&stage_ctrl));

        let mut seen_dsts: HashSet<PathBuf> = HashSet::with_capacity(orig_len);
        let mut staged_items: Vec<PendingMetaDl> = Vec::with_capacity(orig_len);
        let mut staged_meta: Vec<(usize, PathBuf, PathBuf, String, bool)> =
            Vec::with_capacity(orig_len);
        for (orig_idx, mut item) in pending_meta_dls.into_iter().enumerate() {
            if !seen_dsts.insert(item.dst.clone()) {
                continue;
            }
            let final_dst = item.dst;
            let staged_path = stage_dir.join(format!("{:06}.stage", orig_idx));
            let rel_path = item.rel_path.clone();
            let require_existing_parent = item.require_existing_parent;
            item.dst = staged_path.clone();
            staged_items.push(item);
            staged_meta.push((
                orig_idx,
                staged_path,
                final_dst,
                rel_path,
                require_existing_parent,
            ));
        }

        let mut dl_outcome = self
            .run_concurrent_meta_downloads(
                staged_items,
                req.drive_id,
                req.read_pool,
                req.num_threads,
                req.meta_download_cap,
                req.job_id,
                Some(&stage_ctrl),
            )
            .await;

        let mut ready_moves: Vec<StagedMetaMove> = Vec::new();
        for (staged_idx, (orig_idx, staged_path, final_dst, rel_path, require_existing_parent)) in
            staged_meta.into_iter().enumerate()
        {
            if let Some(ev) = dl_outcome
                .events
                .get_mut(staged_idx)
                .and_then(|slot| slot.take())
            {
                ready_moves.push(StagedMetaMove {
                    orig_idx,
                    staged_path,
                    final_dst,
                    rel_path,
                    require_existing_parent,
                    event: ev,
                });
            }
        }

        stage_cancel_guard.disarm();

        StagedMetaDownloadBatch {
            stage_guard: Some(stage_guard),
            orig_len,
            ready_moves,
            errors: dl_outcome.errors,
            was_cancelled: dl_outcome.was_cancelled,
        }
    }

    /// Moves previously staged metadata files into their final target paths and cleans up the
    /// staging directory. Caller should hold `strm_dir_locks` when applicable.
    pub(super) async fn commit_staged_meta_downloads(
        mut batch: StagedMetaDownloadBatch,
        ctrl: Option<&JobControl>,
    ) -> MetaDownloadBatchOutcome {
        let mut final_events: Vec<Option<DownstreamChangeEvent>> = vec![None; batch.orig_len];
        let mut moved_count = 0usize;
        let mut errors = std::mem::take(&mut batch.errors);
        let mut was_cancelled = batch.was_cancelled;
        let ready_moves = std::mem::take(&mut batch.ready_moves);

        // Declare cancel_guard after `batch` so dropping this future cancels in-flight
        // cross-device fallback copies before `batch`'s StageDirGuard::drop runs.
        let (move_ctrl, mut cancel_guard) = match ctrl {
            Some(parent) => {
                let child = Arc::new(JobControl::new());
                parent.link_child(&child);
                let guard = CancelOnDrop::new(Arc::clone(&child));
                (Some(child), Some(guard))
            }
            None => (None, None),
        };

        if !ready_moves.is_empty() {
            let move_ctrl_blocking = move_ctrl.clone();
            let move_results = tokio::task::spawn_blocking(move || {
                ready_moves
                    .into_iter()
                    .map(|mut mv| {
                        let res = move_staged_file(
                            &mv.staged_path,
                            &mv.final_dst,
                            mv.require_existing_parent,
                            move_ctrl_blocking.as_deref(),
                        );
                        mv.event.local_path = mv.final_dst.to_string_lossy().to_string();
                        (mv.orig_idx, mv.rel_path, mv.final_dst, mv.event, res)
                    })
                    .collect::<Vec<_>>()
            })
            .await;
            match move_results {
                Ok(results) => {
                    for (orig_idx, rel_path, final_dst, ev, res) in results {
                        match res {
                            Ok(StagedMoveOutcome::Moved) => {
                                moved_count += 1;
                                final_events[orig_idx] = Some(ev);
                            }
                            Ok(StagedMoveOutcome::SkippedDeletedParent) => {
                                tracing::info!(
                                    dst = %final_dst.display(),
                                    rel_path = %rel_path,
                                    "Skipped committing staged metadata because target parent directory was deleted concurrently"
                                );
                            }
                            Err(e) => {
                                if move_ctrl.as_ref().is_some_and(|c| c.is_cancelled()) {
                                    was_cancelled = true;
                                } else {
                                    errors.push(format!("{}: {}", rel_path, e));
                                }
                            }
                        }
                    }
                }
                Err(e) => {
                    errors.push(format!("元数据暂存落盘任务异常: {}", e));
                }
            }
        }

        if let Some(guard) = cancel_guard.as_mut() {
            guard.disarm();
        }
        batch.cleanup_async().await;

        MetaDownloadBatchOutcome {
            was_cancelled,
            downloaded: moved_count,
            events: final_events,
            errors,
        }
    }

    /// Downloads metadata files into a per-run same-filesystem staging directory outside
    /// `strm_dir_locks`, then briefly re-acquires `strm_dir_locks` (when `req.lock_roots` is
    /// provided) to atomically rename staged files into their final target paths and removes the
    /// staging directory on completion, error, or cancellation.
    pub(super) async fn run_staged_meta_downloads(
        &self,
        pending_meta_dls: Vec<PendingMetaDl>,
        req: StagedMetaDownloadReq<'_>,
    ) -> MetaDownloadBatchOutcome {
        if pending_meta_dls.is_empty() {
            return MetaDownloadBatchOutcome {
                was_cancelled: false,
                downloaded: 0,
                events: Vec::new(),
                errors: Vec::new(),
            };
        }

        let lock_roots = req.lock_roots;
        let stage_ctrl = Arc::new(JobControl::new());
        if let Some(parent) = req.task_ctrl {
            parent.link_child(&stage_ctrl);
        }
        let stage_req = StagedMetaDownloadReq {
            task_ctrl: Some(&stage_ctrl),
            ..req
        };
        let mut batch = self
            .download_meta_to_stage(pending_meta_dls, stage_req)
            .await;

        if batch.ready_moves.is_empty() {
            let orig_len = batch.orig_len;
            let errors = std::mem::take(&mut batch.errors);
            let was_cancelled = batch.was_cancelled;
            batch.cleanup_async().await;
            return MetaDownloadBatchOutcome {
                was_cancelled,
                downloaded: 0,
                events: vec![None; orig_len],
                errors,
            };
        }

        if stage_ctrl.is_cancelled() {
            let orig_len = batch.orig_len;
            let errors = std::mem::take(&mut batch.errors);
            batch.cleanup_async().await;
            return MetaDownloadBatchOutcome {
                was_cancelled: true,
                downloaded: 0,
                events: vec![None; orig_len],
                errors,
            };
        }

        let reacquire_res = match lock_roots {
            Some(roots) if !roots.is_empty() => self
                .lock_for_strm_dirs_cancellable(roots, Some(stage_ctrl.as_ref()))
                .await
                .map(Some),
            _ => Ok(None),
        };
        match reacquire_res {
            Ok(_fs_guard) => {
                Self::commit_staged_meta_downloads(batch, Some(stage_ctrl.as_ref())).await
            }
            Err(_) => {
                let orig_len = batch.orig_len;
                let errors = std::mem::take(&mut batch.errors);
                batch.cleanup_async().await;
                MetaDownloadBatchOutcome {
                    was_cancelled: true,
                    downloaded: 0,
                    events: vec![None; orig_len],
                    errors,
                }
            }
        }
    }

    pub(super) async fn build_oversized_meta_approval_batch(
        &self,
        task: &SyncTask,
        items: Vec<PendingOversizedMetaItem>,
        dry_run: bool,
    ) -> Option<PendingApprovalBatch> {
        if dry_run || !task.oversized_meta_approval_enabled || items.is_empty() {
            return None;
        }
        let ignored = self
            .db
            .list_ignored_oversized_meta(&task.id)
            .await
            .unwrap_or_default();
        let mut filtered: Vec<PendingOversizedMetaItem> = items
            .into_iter()
            .filter(|item| ignored.get(&item.item_key).copied() != Some(item.file_size))
            .collect();
        if filtered.is_empty() {
            return None;
        }
        filtered.sort_by(|a, b| {
            b.file_size
                .cmp(&a.file_size)
                .then_with(|| a.rel_path.cmp(&b.rel_path))
        });
        filtered.truncate(200);
        let total_bytes: i64 = filtered.iter().map(|i| i.file_size.max(0)).sum();
        let limit_mb = filtered
            .first()
            .map(|i| i.limit_mb)
            .unwrap_or(task.max_meta_size_mb);
        Some(PendingApprovalBatch {
            id: Uuid::new_v4().to_string(),
            kind: ApprovalBatchKind::OversizedMeta,
            task_id: task.id.clone(),
            task_name: task.name.clone(),
            created_at: Utc::now(),
            reason: format_oversized_meta_reason(filtered.len(), total_bytes, limit_mb),
            breaker_meta: None,
            delete_strm_paths: Vec::new(),
            delete_folder_paths: Vec::new(),
            delete_meta_paths: Vec::new(),
            oversized_meta_items: filtered,
        })
    }

    pub(super) async fn enqueue_oversized_meta_approval_if_needed(
        &self,
        task: &SyncTask,
        items: Vec<PendingOversizedMetaItem>,
        dry_run: bool,
        drive_lock_held: bool,
        task_ctrl: Option<&Arc<JobControl>>,
    ) -> Result<Option<String>> {
        let Some(batch) = self
            .build_oversized_meta_approval_batch(task, items, dry_run)
            .await
        else {
            return Ok(None);
        };
        if !task.drive_id.is_empty() && !drive_lock_held {
            let lock = self.lock_for_drive(&task.drive_id);
            let _guard = lock_mutex_cancellable(&lock, task_ctrl.map(|v| &**v)).await?;
            self.db.save_pending_approval(&batch).await?;
        } else {
            self.db.save_pending_approval(&batch).await?;
        }
        crate::metrics::record_oversized_meta_action("enqueued");
        tracing::warn!(
            task_id = %task.id,
            batch_id = %batch.id,
            item_count = batch.oversized_meta_items.len(),
            limit_mb = task.max_meta_size_mb,
            "Enqueued oversized metadata approval batch"
        );
        self.emit_log("WARN", "OversizedMetaGuard", &batch.reason);
        Ok(Some(batch.id))
    }

    pub(super) async fn stage_or_upload_cloud_meta_item(
        req: StageCloudMetaItemReq<'_>,
        stats: &mut SyncExecutionStats,
        pending_meta_dls: &mut Vec<PendingMetaDl>,
        staged_meta_dsts: &mut HashSet<PathBuf>,
        pending_meta_ups: &mut Vec<MetaUploadItem>,
        pending_oversized_meta: &mut Vec<PendingOversizedMetaItem>,
        upload_preload_budget: &mut UploadPreloadBudget,
    ) -> Option<usize> {
        let task = req.task;
        let node = req.node;
        let full_cp = req.full_cp;
        let rel_path = req.rel_path;
        let strm_root = req.strm_root;
        let upload_exts = req.upload_exts;
        let dry_run = req.dry_run;
        let strm_root_owned = strm_root.to_path_buf();
        let rel_path_owned = rel_path.to_string();
        let task_owned = task.clone();
        let expected_md5 = node.md5_checksum.clone();
        let expected_size = node.size;
        let cloud_mtime = node.modified_time;
        let ext = file_ext_lower(&node.name);
        let can_upload = upload_exts.contains(&ext) && !is_stream_tech_cache(&node.name);
        let planned_delete_files = req.planned_delete_files.to_vec();
        let planned_delete_folders = req.planned_delete_folders.to_vec();
        let planned_delete_strms = req.planned_delete_strms.to_vec();
        let mut preload_budget = *upload_preload_budget;
        let (dst, dec, preloaded_upload_bytes, updated_budget) = match tokio::task::spawn_blocking(
            move || -> Result<(PathBuf, AliveMetaDecision, Option<Vec<u8>>, UploadPreloadBudget)> {
                let dst = Self::join_rel(&strm_root_owned, &rel_path_owned)?;
                let doomed = planned_delete_files
                    .iter()
                    .any(|d| crate::path_utils::path_eq(&dst, d))
                    || planned_delete_folders
                        .iter()
                        .any(|f| crate::path_utils::path_eq_or_starts_with(&dst, f))
                    || (task_owned.enable_paired_orphan_gc
                        && is_doomed_by_paired_strm_gc(
                            &dst,
                            &planned_delete_strms,
                            task_owned.protect_subtitles_on_delete,
                        ));
                let dec = if doomed {
                    evaluate_alive_metadata(
                        &task_owned,
                        AliveMetaInput {
                            cloud_exists: true,
                            local_exists: false,
                            same_content: false,
                            cloud_mtime,
                            local_mtime: 0,
                            cloud_explicitly_deleted_event: false,
                            allowed_for_upload: can_upload,
                        },
                    )
                } else {
                    evaluate_cloud_alive_metadata(
                        &task_owned,
                        CloudAliveMetaInput {
                            local_path: &dst,
                            cloud_size: expected_size,
                            cloud_md5: &expected_md5,
                            cloud_mtime,
                            allowed_for_upload: can_upload,
                        },
                    )
                };
                let preloaded_bytes =
                    if !dry_run && dec == AliveMetaDecision::UploadOverwriteToCloud {
                        preload_budget.try_preload_file(&dst)
                    } else {
                        None
                    };
                Ok((dst, dec, preloaded_bytes, preload_budget))
            },
        )
        .await
        {
            Ok(Ok(quad)) => quad,
            Ok(Err(e)) => {
                tracing::warn!(
                    rel = %rel_path,
                    error = %e,
                    "Skipping unsafe metadata path in incremental sync"
                );
                stats.errors.push(format!("{}: {}", rel_path, e));
                return None;
            }
            Err(e) => {
                stats.errors.push(format!("{}: {}", rel_path, e));
                return None;
            }
        };
        *upload_preload_budget = updated_budget;

        match dec {
            AliveMetaDecision::DownloadFromCloud | AliveMetaDecision::OverwriteLocalFromCloud => {
                if !staged_meta_dsts.insert(dst.clone()) {
                    return None;
                }
                if task.max_meta_size_mb > 0 {
                    let max_bytes = (task.max_meta_size_mb as i64).saturating_mul(1024 * 1024);
                    if node.size > max_bytes {
                        let use_local_mount = task.meta_download_source
                            == MetaDownloadSource::LocalMount
                            && !task.local_mount_root.trim().is_empty();
                        if !dry_run {
                            let source = if use_local_mount {
                                "local_mount"
                            } else {
                                "cloud"
                            };
                            crate::metrics::record_oversized_meta_skipped("incremental", source);
                            tracing::warn!(
                                task_id = %task.id,
                                rel_path = %rel_path,
                                file_id = %node.id,
                                file_size = node.size,
                                limit_mb = task.max_meta_size_mb,
                                mode = "incremental",
                                source = source,
                                "Skipped oversized metadata file"
                            );
                        }
                        stats.meta_oversize_skipped += 1;
                        if stats.oversized_meta_items.len() < 200 {
                            stats.oversized_meta_items.push(OversizedMetaSummary {
                                rel_path: rel_path.to_string(),
                                file_size: node.size,
                                limit_mb: task.max_meta_size_mb,
                            });
                        }
                        if stats.sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
                            let size_mb = node.size as f64 / (1024.0 * 1024.0);
                            stats.sample_actions.push(format!(
                                "[跳过超大元数据] {} ({:.1} MB > {} MB)",
                                rel_path, size_mb, task.max_meta_size_mb
                            ));
                        }
                        if !dry_run
                            && task.oversized_meta_approval_enabled
                            && pending_oversized_meta.len() < 200
                        {
                            pending_oversized_meta.push(PendingOversizedMetaItem {
                                item_key: if !node.id.is_empty() {
                                    node.id.clone()
                                } else {
                                    rel_path.to_string()
                                },
                                drive_id: node.drive_id.clone(),
                                file_id: node.id.clone(),
                                rel_path: rel_path.to_string(),
                                full_cloud_path: full_cp.to_string(),
                                dst_path: dst.to_string_lossy().to_string(),
                                local_mount_root: task.local_mount_root.clone(),
                                use_local_mount,
                                file_size: node.size,
                                limit_mb: task.max_meta_size_mb,
                            });
                        }
                        return None;
                    }
                }
                if dry_run {
                    stats.meta_downloaded += 1;
                    if stats.sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
                        stats.sample_actions.push(format!("[+元数据] {}", rel_path));
                    }
                    return None;
                }
                let use_local_mount = task.meta_download_source == MetaDownloadSource::LocalMount
                    && !task.local_mount_root.trim().is_empty();
                let idx = pending_meta_dls.len();
                pending_meta_dls.push(PendingMetaDl {
                    node: node.clone(),
                    full_cp: full_cp.to_string(),
                    rel_path: rel_path.to_string(),
                    dst,
                    local_mount_root: task.local_mount_root.clone(),
                    use_local_mount,
                    is_overwrite: dec == AliveMetaDecision::OverwriteLocalFromCloud,
                    require_existing_parent: false,
                });
                Some(idx)
            }
            AliveMetaDecision::UploadOverwriteToCloud => {
                if dry_run {
                    stats.meta_uploaded += 1;
                    return None;
                }
                pending_meta_ups.push(MetaUploadItem {
                    drive_id: node.drive_id.clone(),
                    parent_id: node.parent_id.clone(),
                    existing_file_id: Some(node.id.clone()),
                    file_name: node.name.clone(),
                    rel_path: rel_path.to_string(),
                    src: dst,
                    preloaded_bytes: preloaded_upload_bytes,
                });
                None
            }
            _ => None,
        }
    }

    /// Claims a pending approval batch and spawns its execution in a tracked background job,
    /// returning the `job_id` immediately to avoid HTTP reverse-proxy timeouts.
    pub async fn spawn_approve_pending_batch_with_selection(
        &self,
        batch_id: &str,
        selected_keys: Option<Vec<String>>,
    ) -> Result<TaskRunStartResponse> {
        if self.is_shutting_down() {
            bail!("服务正在关闭，无法启动审批任务");
        }
        let claim_guard = self
            .try_claim_pending_approval(batch_id)
            .ok_or_else(|| ApprovalBatchInFlightError::new(batch_id))?;
        let batch = self
            .db
            .get_pending_approval(batch_id)
            .await?
            .ok_or_else(|| ApprovalBatchNotFoundError::new(batch_id))?;

        let (action_label, initial_phase) = match batch.kind {
            ApprovalBatchKind::OversizedMeta => {
                validate_oversized_meta_selected_keys(selected_keys.as_deref())?;
                self.db
                    .get_task(&batch.task_id)
                    .await?
                    .ok_or_else(|| anyhow!("关联同步任务 '{}' 不存在", batch.task_id))?;
                ("放行拉取超大元数据", "正在准备流式下载...")
            }
            ApprovalBatchKind::DeleteCircuitBreaker => {
                let cfg = self.db.load_config()?;
                self.resolve_delete_approval_target(&batch, &cfg).await?;
                ("放行挂起删除批次", "正在等待目录锁...")
            }
        };

        let job_guard = self.begin_job(
            "approval_execute",
            &batch.task_id,
            &batch.task_name,
            action_label,
            initial_phase,
        );
        let job_id = job_guard.id().to_string();
        let task_name = batch.task_name.clone();
        let coord = self.clone();
        let t0 = Instant::now();

        let spawned = self.spawn_background_task(async move {
            let _claim_guard = claim_guard;
            let batch_kind = batch.kind;
            let batch_task_name = batch.task_name.clone();
            let res = match batch_kind {
                ApprovalBatchKind::OversizedMeta => {
                    coord
                        .execute_oversized_meta_approval_batch_with_job(
                            batch,
                            selected_keys,
                            t0,
                            job_guard,
                        )
                        .await
                }
                ApprovalBatchKind::DeleteCircuitBreaker => {
                    coord
                        .execute_delete_approval_batch_with_job(batch, t0, job_guard)
                        .await
                }
            };
            if let Err(err) = res {
                let scope = match batch_kind {
                    ApprovalBatchKind::OversizedMeta => "OversizedMetaGuard",
                    ApprovalBatchKind::DeleteCircuitBreaker => "DeleteGuard",
                };
                coord.emit_log(
                    "ERROR",
                    scope,
                    format!("后台执行任务 '{}' 的审批批次失败: {}", batch_task_name, err),
                );
            }
        });

        if !spawned {
            bail!("服务正在关闭，无法启动审批任务");
        }

        Ok(TaskRunStartResponse {
            started: true,
            job_id,
            message: format!(
                "已启动「{}」后台{}，可在顶部进度条查看实时进度或随时停止",
                task_name, action_label
            ),
        })
    }

    pub async fn approve_pending_batch(&self, batch_id: &str) -> Result<SyncExecutionStats> {
        self.approve_pending_batch_with_selection(batch_id, None)
            .await
    }

    pub async fn approve_pending_batch_with_selection(
        &self,
        batch_id: &str,
        selected_keys: Option<Vec<String>>,
    ) -> Result<SyncExecutionStats> {
        let _claim_guard = self
            .try_claim_pending_approval(batch_id)
            .ok_or_else(|| anyhow!("待审批批次 '{}' 正在执行中", batch_id))?;
        let t0 = Instant::now();
        let batch = self
            .db
            .get_pending_approval(batch_id)
            .await?
            .ok_or_else(|| anyhow!("待审批批次 '{}' 不存在", batch_id))?;
        if batch.kind == ApprovalBatchKind::OversizedMeta {
            return self
                .execute_oversized_meta_approval_batch(batch, selected_keys, t0)
                .await;
        }
        let job_guard = self.begin_job(
            "approval_execute",
            &batch.task_id,
            &batch.task_name,
            "放行挂起删除批次",
            "正在等待目录锁...",
        );
        self.execute_delete_approval_batch_with_job(batch, t0, job_guard)
            .await
    }

    async fn resolve_delete_approval_target(
        &self,
        batch: &PendingApprovalBatch,
        cfg: &AppConfig,
    ) -> Result<(Option<SyncTask>, Vec<PathBuf>)> {
        if is_emby_default_root_approval_batch(batch) {
            let roots = resolve_default_strm_output_roots(cfg)?;
            return Ok((None, roots));
        }
        let task = self.db.get_task(&batch.task_id).await?.ok_or_else(|| {
            anyhow!(
                "关联同步任务 '{}' 不存在，已拒绝执行挂起删除批次",
                batch.task_id
            )
        })?;
        let effective_roots = Self::collect_task_strm_roots(&task);
        if effective_roots.is_empty() {
            bail!(
                "关联同步任务 '{}' 未配置有效的 STRM 输出目录，已拒绝执行挂起删除批次",
                task.name
            );
        }
        Ok((Some(task), effective_roots))
    }

    async fn reverify_approval_batch_and_task(
        &self,
        batch_id: &str,
        locked_root_keys: &std::collections::BTreeSet<String>,
        expected_drive_id: Option<&str>,
    ) -> Result<(
        PendingApprovalBatch,
        Option<SyncTask>,
        Vec<PathBuf>,
        AppConfig,
    )> {
        let batch = self
            .db
            .get_pending_approval(batch_id)
            .await?
            .ok_or_else(|| anyhow!("待审批批次 '{}' 不存在", batch_id))?;
        let cfg = self.db.load_config()?;
        let (live_task, effective_roots) =
            self.resolve_delete_approval_target(&batch, &cfg).await?;
        let target_label = live_task
            .as_ref()
            .map(|t| t.name.as_str())
            .unwrap_or(batch.task_name.as_str());
        if normalized_strm_root_keys(&effective_roots) != *locked_root_keys {
            bail!(
                "关联同步任务 '{}' 的 STRM 输出目录在等待锁期间发生变更，已拒绝执行挂起删除批次，请重试",
                target_label
            );
        }
        if let Some(drive_id) = expected_drive_id {
            if live_task.as_ref().map(|t| t.drive_id.as_str()) != Some(drive_id) {
                bail!(
                    "关联同步任务 '{}' 的绑定网盘在等待锁期间发生变更，已拒绝执行挂起删除批次，请重试",
                    target_label
                );
            }
        }
        Ok((batch, live_task, effective_roots, cfg))
    }

    async fn execute_delete_approval_batch_with_job(
        &self,
        batch: PendingApprovalBatch,
        t0: Instant,
        job_guard: ActiveJobGuard,
    ) -> Result<SyncExecutionStats> {
        let batch_id = batch.id.as_str();
        let cfg = self.db.load_config()?;
        let (initial_task, task_strm_roots) =
            self.resolve_delete_approval_target(&batch, &cfg).await?;
        let locked_root_keys = normalized_strm_root_keys(&task_strm_roots);
        if let Some(ref task) = initial_task {
            self.ensure_task_mount_healthy(task, &cfg).await?;
        }

        let job_id = job_guard.id().to_string();
        let job_ctrl = job_guard.control();

        // Acquire `strm_dir_locks` for ALL effective task STRM roots FIRST
        // (strict ordering: `strm_dir_locks` -> `drive_locks`) and hold it across
        // live-state verification and local deletions.
        let _fs_guard = self
            .lock_for_strm_dirs_cancellable(&task_strm_roots, Some(&job_ctrl))
            .await?;
        if job_ctrl.is_cancelled() {
            bail!("任务已取消");
        }

        // Re-verify batch and task immediately after acquiring `_fs_guard` so edits while
        // waiting on `strm_dir_locks` cannot run against unlocked roots or a stale drive_id.
        let (mut batch, mut live_task, mut effective_roots, mut live_cfg) = self
            .reverify_approval_batch_and_task(batch_id, &locked_root_keys, None)
            .await?;
        if let Some(ref task) = live_task {
            let initial_mount_group = initial_task
                .as_ref()
                .map(|t| t.mount_check_group_id.as_str());
            if initial_mount_group != Some(task.mount_check_group_id.as_str()) {
                self.ensure_task_mount_healthy(task, &live_cfg).await?;
            }
        }
        let mut is_emby_delete_batch = batch
            .reason
            .starts_with(crate::db::EMBY_DELETE_APPROVAL_REASON_PREFIX);

        // Briefly acquire `drive_locks` as a write-barrier and snapshot indexed cloud
        // nodes from SQLite without holding `drive_locks` across any disk I/O.
        let locked_drive_id = live_task
            .as_ref()
            .map(|t| t.drive_id.trim().to_string())
            .filter(|d| !d.is_empty());
        let preloaded_cloud_subtrees = if let Some(locked_drive_id) = locked_drive_id {
            let lock = self.lock_for_drive(&locked_drive_id);
            let _drive_guard = lock_mutex_owned_cancellable(lock, Some(&job_ctrl)).await?;
            if job_ctrl.is_cancelled() {
                bail!("任务已取消");
            }
            (batch, live_task, effective_roots, live_cfg) = self
                .reverify_approval_batch_and_task(
                    batch_id,
                    &locked_root_keys,
                    Some(&locked_drive_id),
                )
                .await?;
            is_emby_delete_batch = batch
                .reason
                .starts_with(crate::db::EMBY_DELETE_APPROVAL_REASON_PREFIX);
            if is_emby_delete_batch {
                None
            } else if let Some(task_for_db) = live_task.clone() {
                Some(
                    self.db
                        .run_blocking(move |db| preload_approval_cloud_subtrees(&db, &task_for_db))
                        .await?,
                )
            } else {
                None
            }
        } else {
            None
        };
        if job_ctrl.is_cancelled() {
            bail!("任务已取消");
        }
        self.update_job_progress(&job_id, "正在校验最新状态并执行挂起删除...", 0, None);

        let mut stats = SyncExecutionStats {
            task_id: batch.task_id.clone(),
            task_name: batch.task_name.clone(),
            mode: "delete_approved".into(),
            ..Default::default()
        };

        let batch_id_owned = batch_id.to_string();
        let delete_folder_paths = batch.delete_folder_paths;
        let delete_strm_paths = batch.delete_strm_paths;
        let delete_meta_paths = batch.delete_meta_paths;
        let job_ctrl_bg = job_ctrl.clone();
        let outcome = tokio::task::spawn_blocking(move || -> Result<ApprovalDeleteOutcome> {
            let live_snapshot = if is_emby_delete_batch {
                None
            } else if let Some(ref task) = live_task {
                match preloaded_cloud_subtrees {
                    Some(subtrees) => {
                        Some(build_approval_live_snapshot_from_cloud(task, subtrees)?)
                    }
                    None => Some(build_approval_live_snapshot_from_local(task, &job_ctrl_bg)?),
                }
            } else {
                bail!(
                    "挂起删除批次 '{}' 缺少关联同步任务，已拒绝执行",
                    batch_id_owned
                );
            };
            if job_ctrl_bg.is_cancelled() {
                bail!("任务已取消");
            }
            let (
                meta_exts,
                protect_subs,
                enable_orphan_gc,
                clean_empty_folders,
                direct_folder_delete_fastpath,
            ) = match live_task {
                Some(ref task) => (
                    parse_ext_set(&task.meta_exts),
                    task.protect_subtitles_on_delete,
                    task.enable_paired_orphan_gc,
                    task.clean_empty_folders,
                    task.direct_folder_delete_fastpath,
                ),
                None => (
                    parse_ext_set(&live_cfg.strm_defaults.default_meta_exts),
                    true,
                    true,
                    false,
                    false,
                ),
            };
            execute_approval_deletions_blocking(ApprovalDeleteContext {
                batch_id: batch_id_owned,
                effective_roots,
                delete_folder_paths,
                delete_strm_paths,
                delete_meta_paths,
                meta_exts,
                protect_subs,
                enable_orphan_gc,
                clean_empty_folders,
                direct_folder_delete_fastpath,
                live_snapshot,
            })
        })
        .await
        .map_err(|e| anyhow!("审批删除执行任务异常: {}", e))??;

        stats.strm_deleted = outcome.strm_deleted;
        stats.meta_deleted_or_gc = outcome.meta_deleted_or_gc;
        stats.folders_fast_deleted = outcome.folders_fast_deleted;
        stats.sample_actions = outcome.sample_actions;
        // Only remove the pending approval row once all local deletions succeeded so failed
        // deletes never silently drop the approval batch.
        let _ = self.db.take_pending_approval(batch_id).await?;
        stats.duration_ms = t0.elapsed().as_millis();
        self.db.append_history(&stats).await?;
        let outcome_label = if !stats.errors.is_empty() {
            "error"
        } else {
            "success"
        };
        crate::metrics::record_sync_run(
            "approval_execute",
            outcome_label,
            stats.duration_ms as f64 / 1000.0,
        );
        self.emit_log(
            "SUCCESS",
            "DeleteGuard",
            format!(
                "已放行任务 '{}' 的挂起删除批次（清理 {} 个 STRM）",
                batch.task_name, stats.strm_deleted
            ),
        );
        Ok(stats)
    }

    async fn execute_oversized_meta_approval_batch(
        &self,
        batch: PendingApprovalBatch,
        selected_keys: Option<Vec<String>>,
        t0: Instant,
    ) -> Result<SyncExecutionStats> {
        let job_guard = self.begin_job(
            "approval_execute",
            &batch.task_id,
            &batch.task_name,
            "放行拉取超大元数据",
            "正在准备流式下载...",
        );
        self.execute_oversized_meta_approval_batch_with_job(batch, selected_keys, t0, job_guard)
            .await
    }

    async fn execute_oversized_meta_approval_batch_with_job(
        &self,
        batch: PendingApprovalBatch,
        selected_keys: Option<Vec<String>>,
        t0: Instant,
        job_guard: ActiveJobGuard,
    ) -> Result<SyncExecutionStats> {
        validate_oversized_meta_selected_keys(selected_keys.as_deref())?;
        let task = self
            .db
            .get_task(&batch.task_id)
            .await?
            .ok_or_else(|| anyhow!("关联同步任务 '{}' 不存在", batch.task_id))?;
        let job_id = job_guard.id().to_string();
        let job_ctrl = job_guard.control();

        let selected_set: Option<HashSet<String>> =
            selected_keys.map(|keys| keys.into_iter().collect());

        let mut to_download: Vec<PendingOversizedMetaItem> = Vec::new();
        let mut to_ignore: Vec<(String, i64)> = Vec::new();
        for item in batch.oversized_meta_items {
            let picked = match &selected_set {
                Some(set) => set.contains(&item.item_key),
                None => true,
            };
            if picked {
                to_download.push(item);
            } else {
                to_ignore.push((item.item_key, item.file_size));
            }
        }

        let mut stats = SyncExecutionStats {
            task_id: batch.task_id.clone(),
            task_name: batch.task_name.clone(),
            mode: "oversized_meta_approved".into(),
            ..Default::default()
        };

        let task_strm_roots = Self::collect_task_strm_roots(&task);
        let base_strm_root = PathBuf::from(&task.strm_output_dir);
        let mut pending_dls: Vec<PendingMetaDl> = Vec::with_capacity(to_download.len());
        let mut dl_items: Vec<PendingOversizedMetaItem> = Vec::with_capacity(to_download.len());
        let mut failed_items: Vec<PendingOversizedMetaItem> = Vec::new();
        for item in to_download {
            let dst_path = PathBuf::from(&item.dst_path);
            let within_root = task_strm_roots
                .iter()
                .any(|r| !r.as_os_str().is_empty() && dst_path.starts_with(r))
                || (!base_strm_root.as_os_str().is_empty()
                    && dst_path.starts_with(&base_strm_root));
            if !within_root {
                stats.errors.push(format!(
                    "{}: 目标路径超出任务输出目录，已拒绝下载",
                    item.rel_path
                ));
                failed_items.push(item);
                continue;
            }
            let file_name = Path::new(&item.rel_path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| item.rel_path.clone());
            pending_dls.push(PendingMetaDl {
                node: CloudNode {
                    id: item.file_id.clone(),
                    drive_id: if item.drive_id.is_empty() {
                        task.drive_id.clone()
                    } else {
                        item.drive_id.clone()
                    },
                    parent_id: String::new(),
                    name: file_name,
                    mime_type: String::new(),
                    is_dir: false,
                    size: item.file_size,
                    md5_checksum: String::new(),
                    modified_time: 0,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                },
                full_cp: item.full_cloud_path.clone(),
                rel_path: item.rel_path.clone(),
                dst: dst_path,
                local_mount_root: item.local_mount_root.clone(),
                use_local_mount: item.use_local_mount,
                is_overwrite: false,
                require_existing_parent: false,
            });
            dl_items.push(item);
        }

        if !pending_dls.is_empty() {
            let needs_drive_api = pending_dls.iter().any(|d| !d.use_local_mount);
            let read_pool = if needs_drive_api {
                let drive = self
                    .db
                    .get_drive(&task.drive_id)
                    .await?
                    .ok_or_else(|| anyhow!("关联网盘 '{}' 不存在", task.drive_id))?;
                let acc = self
                    .db
                    .get_account(&drive.account_id)
                    .await?
                    .ok_or_else(|| anyhow!("关联 Google 账号 '{}' 不存在", drive.account_id))?;
                self.resolve_drive_read_pool_cached(&drive, &acc).await
            } else {
                ResolvedReadPool {
                    accounts: Arc::new(Vec::new()),
                    pool_key: String::new(),
                    strategy: PoolScheduleStrategy::RoundRobin,
                    cooldown_base_secs: 60,
                }
            };
            let lock_roots = if task_strm_roots.is_empty() {
                None
            } else {
                Some(task_strm_roots.as_slice())
            };
            let dl_outcome = {
                let dl_fut = self.run_staged_meta_downloads(
                    pending_dls,
                    StagedMetaDownloadReq {
                        stage_parent: &base_strm_root,
                        lock_roots,
                        drive_id: &task.drive_id,
                        read_pool: &read_pool,
                        num_threads: task.num_threads,
                        meta_download_cap: task.meta_download_cap,
                        job_id: Some(&job_id),
                        task_ctrl: Some(&job_ctrl),
                    },
                );
                // Declare cancel_guard after dl_fut so dropping this future cancels
                // job_ctrl before dl_fut's StageDirGuard::drop runs.
                let mut cancel_guard = CancelOnDrop::new(Arc::clone(&job_ctrl));
                let outcome = dl_fut.await;
                cancel_guard.disarm();
                outcome
            };
            if dl_outcome.was_cancelled {
                bail!("任务已取消");
            }
            stats.meta_downloaded = dl_outcome.downloaded;
            stats.errors.extend(dl_outcome.errors);
            for (idx, item) in dl_items.into_iter().enumerate() {
                let succeeded = dl_outcome.events.get(idx).is_some_and(|ev| ev.is_some());
                if succeeded {
                    if stats.sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
                        stats
                            .sample_actions
                            .push(format!("[放行超大元数据] {}", item.rel_path));
                    }
                } else {
                    failed_items.push(item);
                }
            }
        }

        if !to_ignore.is_empty() {
            self.db
                .record_ignored_oversized_meta(&batch.task_id, to_ignore.clone())
                .await?;
            stats.meta_oversize_skipped = to_ignore.len();
        }
        if failed_items.is_empty() {
            let _ = self.db.take_pending_approval(&batch.id).await?;
        } else {
            let total_bytes: i64 = failed_items.iter().map(|i| i.file_size.max(0)).sum();
            let limit_mb = failed_items
                .first()
                .map(|i| i.limit_mb)
                .unwrap_or(task.max_meta_size_mb);
            let pruned_batch = PendingApprovalBatch {
                id: batch.id.clone(),
                kind: batch.kind,
                task_id: batch.task_id.clone(),
                task_name: batch.task_name.clone(),
                created_at: batch.created_at,
                reason: format_oversized_meta_reason(failed_items.len(), total_bytes, limit_mb),
                breaker_meta: batch.breaker_meta,
                delete_strm_paths: batch.delete_strm_paths,
                delete_folder_paths: batch.delete_folder_paths,
                delete_meta_paths: batch.delete_meta_paths,
                oversized_meta_items: failed_items,
            };
            self.db.replace_pending_approval(&pruned_batch).await?;
        }
        stats.duration_ms = t0.elapsed().as_millis();
        self.db.append_history(&stats).await?;
        crate::metrics::record_oversized_meta_action("approved");
        tracing::info!(
            task_id = %batch.task_id,
            batch_id = %batch.id,
            downloaded = stats.meta_downloaded,
            ignored = to_ignore.len(),
            errors = stats.errors.len(),
            "Executed oversized metadata approval batch"
        );
        self.emit_log(
            if stats.errors.is_empty() {
                "SUCCESS"
            } else {
                "WARN"
            },
            "OversizedMetaGuard",
            format!(
                "已处理任务 '{}' 的超大元数据待办：流式拉取 {} 个，忽略 {} 个",
                batch.task_name,
                stats.meta_downloaded,
                to_ignore.len()
            ),
        );
        Ok(stats)
    }

    pub async fn reject_pending_batch(
        &self,
        batch_id: &str,
        mute_task_reminder: bool,
    ) -> Result<()> {
        let _claim_guard = self
            .try_claim_pending_approval(batch_id)
            .ok_or_else(|| ApprovalBatchInFlightError::new(batch_id))?;
        let Some(batch) = self.db.get_pending_approval(batch_id).await? else {
            return Ok(());
        };
        match batch.kind {
            ApprovalBatchKind::DeleteCircuitBreaker => {
                let _ = self.db.take_pending_approval(batch_id).await?;
                self.emit_log("INFO", "CircuitBreaker", "已丢弃挂起的批量删除批次");
            }
            ApprovalBatchKind::OversizedMeta => {
                let pairs: Vec<(String, i64)> = batch
                    .oversized_meta_items
                    .iter()
                    .map(|i| (i.item_key.clone(), i.file_size))
                    .collect();
                let cnt = pairs.len();
                self.db
                    .record_ignored_oversized_meta(&batch.task_id, pairs)
                    .await?;
                if mute_task_reminder {
                    if let Some(mut task) = self.db.get_task(&batch.task_id).await? {
                        task.oversized_meta_approval_enabled = false;
                        self.db.upsert_task(&task).await?;
                    }
                }
                let _ = self.db.take_pending_approval(batch_id).await?;
                if mute_task_reminder {
                    crate::metrics::record_oversized_meta_action("muted");
                    tracing::info!(
                        task_id = %batch.task_id,
                        batch_id = %batch.id,
                        item_count = cnt,
                        "Muted oversized metadata approval reminders for task"
                    );
                    self.emit_log(
                        "INFO",
                        "OversizedMetaGuard",
                        format!(
                            "已忽略任务 '{}' 的 {} 个超大元数据并关闭该任务的超大元数据提醒",
                            batch.task_name, cnt
                        ),
                    );
                } else {
                    crate::metrics::record_oversized_meta_action("rejected");
                    tracing::info!(
                        task_id = %batch.task_id,
                        batch_id = %batch.id,
                        item_count = cnt,
                        "Rejected oversized metadata approval batch"
                    );
                    self.emit_log(
                        "INFO",
                        "OversizedMetaGuard",
                        format!(
                            "已忽略任务 '{}' 的 {} 个超大元数据（后续不再重复提醒）",
                            batch.task_name, cnt
                        ),
                    );
                }
            }
        }
        Ok(())
    }
}

fn validate_oversized_meta_selected_keys(selected_keys: Option<&[String]>) -> Result<()> {
    if let Some(keys) = selected_keys {
        if keys.is_empty() {
            bail!("请至少选择 1 个要放行的超大元数据文件");
        }
    }
    Ok(())
}

#[cfg(test)]
mod startup_cleanup_tests {
    use super::*;

    #[test]
    fn test_cleanup_orphaned_strm_artifacts_removes_stage_dirs_and_meta_tmps() {
        let tmp = tempfile::tempdir().unwrap();
        let strm_root = tmp.path().join("strm");
        let movie_dir = strm_root.join("Movies");
        let stage_dir = strm_root.join(format!("{}deadbeef", META_STAGE_DIR_PREFIX));
        std::fs::create_dir_all(&movie_dir).unwrap();
        std::fs::create_dir_all(stage_dir.join("nested")).unwrap();

        let keep_strm = movie_dir.join("Inception.strm");
        let keep_nfo = movie_dir.join("Inception.nfo");
        let orphan_tmp = movie_dir.join(format!(
            "{}123456{}",
            crate::path_utils::ATOMIC_TMP_FILE_PREFIX,
            crate::path_utils::ATOMIC_TMP_FILE_SUFFIX
        ));
        let keep_other_tmp = movie_dir.join("notes.tmp");
        std::fs::write(&keep_strm, "http://example.com/inception.mkv").unwrap();
        std::fs::write(&keep_nfo, "<movie/>").unwrap();
        std::fs::write(&orphan_tmp, "partial").unwrap();
        std::fs::write(&keep_other_tmp, "user").unwrap();
        std::fs::write(stage_dir.join("nested/poster.jpg"), "partial").unwrap();

        let report = cleanup_orphaned_strm_artifacts(&[strm_root.clone(), strm_root]);
        assert_eq!(report.removed_stage_dirs, 1);
        assert_eq!(report.removed_tmp_files, 1);

        assert!(!stage_dir.exists());
        assert!(!orphan_tmp.exists());
        assert!(keep_strm.exists());
        assert!(keep_nfo.exists());
        assert!(keep_other_tmp.exists());
    }

    #[test]
    fn test_collect_task_strm_roots_includes_mapping_overrides_and_prunes_nested() {
        let tmp = tempfile::tempdir().unwrap();
        let root_a = tmp.path().join("strm_a");
        let root_b = tmp.path().join("strm_b");
        let nested_b = root_b.join("Anime");
        std::fs::create_dir_all(&root_a).unwrap();
        std::fs::create_dir_all(&nested_b).unwrap();

        let make_task = |id: &str, out_dir: &Path, mappings: Vec<TaskFolderMapping>| SyncTask {
            id: id.into(),
            name: id.into(),
            enabled: true,
            drive_id: String::new(),
            cloud_monitor_path: String::new(),
            cloud_monitor_folder_id: String::new(),
            local_mount_root: String::new(),
            strm_output_dir: out_dir.to_string_lossy().to_string(),
            folder_mappings: mappings,
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 2,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Local,
            cloud_link_type: CloudLinkType::Cd2,
            cloud_base_url: String::new(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: false,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            max_meta_size_mb: 10,
            oversized_meta_approval_enabled: false,
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: String::new(),
            enable_paired_orphan_gc: false,
            protect_subtitles_on_delete: false,
            clean_empty_folders: false,
            direct_folder_delete_fastpath: false,
            circuit_breaker_enabled: false,
            max_delete_count: 100,
            max_delete_ratio: 0.5,
            last_run_at: None,
            last_status: String::new(),
        };

        let task1 = make_task(
            "t1",
            &root_a,
            vec![
                TaskFolderMapping {
                    cloud_path: "/Movies".into(),
                    strm_sub_dir: "Movies".into(),
                    ..Default::default()
                },
                TaskFolderMapping {
                    cloud_path: "/Override".into(),
                    strm_sub_dir: root_b.to_string_lossy().to_string(),
                    ..Default::default()
                },
            ],
        );
        let task2 = make_task("t2", &nested_b, vec![]);

        let roots = collect_task_strm_roots(&[task1, task2]);
        let canon_roots: HashSet<PathBuf> = roots
            .iter()
            .map(|p| crate::path_utils::canonicalize_clean(p).unwrap())
            .collect();
        assert_eq!(canon_roots.len(), 2);
        assert!(canon_roots.contains(&crate::path_utils::canonicalize_clean(&root_a).unwrap()));
        assert!(canon_roots.contains(&crate::path_utils::canonicalize_clean(&root_b).unwrap()));
    }

    #[cfg(unix)]
    #[test]
    fn test_cleanup_orphaned_strm_artifacts_traverses_symlinked_root_without_following_inner_symlinks(
    ) {
        let tmp = tempfile::tempdir().unwrap();
        let real_strm = tmp.path().join("real_strm");
        let outside_dir = tmp.path().join("outside");
        let stage_dir = real_strm.join(format!("{}abc123", META_STAGE_DIR_PREFIX));
        std::fs::create_dir_all(&stage_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let inner_tmp = real_strm.join(format!(
            "{}inside{}",
            crate::path_utils::ATOMIC_TMP_FILE_PREFIX,
            crate::path_utils::ATOMIC_TMP_FILE_SUFFIX
        ));
        let outside_tmp = outside_dir.join(format!(
            "{}outside{}",
            crate::path_utils::ATOMIC_TMP_FILE_PREFIX,
            crate::path_utils::ATOMIC_TMP_FILE_SUFFIX
        ));
        std::fs::write(&inner_tmp, b"orphan").unwrap();
        std::fs::write(&outside_tmp, b"keep").unwrap();

        let inner_link = real_strm.join("ext_link");
        std::os::unix::fs::symlink(&outside_dir, &inner_link).unwrap();
        let symlinked_root = tmp.path().join("strm_mount_link");
        std::os::unix::fs::symlink(&real_strm, &symlinked_root).unwrap();

        let report = cleanup_orphaned_strm_artifacts(&[symlinked_root]);
        assert_eq!(report.removed_stage_dirs, 1);
        assert_eq!(report.removed_tmp_files, 1);
        assert!(!stage_dir.exists());
        assert!(!inner_tmp.exists());
        assert!(outside_tmp.exists());
    }

    #[tokio::test]
    async fn test_spawn_startup_strm_artifact_cleanup_waits_for_strm_dir_lock() {
        let tmp = tempfile::tempdir().unwrap();
        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(&strm_root).unwrap();
        let orphan_tmp = strm_root.join(format!(
            "{}locked_test{}",
            crate::path_utils::ATOMIC_TMP_FILE_PREFIX,
            crate::path_utils::ATOMIC_TMP_FILE_SUFFIX
        ));
        std::fs::write(&orphan_tmp, b"partial").unwrap();

        let db = crate::db::Database::open(&tmp.path().join("test.db")).unwrap();
        let coord = SyncCoordinator::new(
            db,
            crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );
        let task = SyncTask {
            id: "t_lock".into(),
            name: "t_lock".into(),
            enabled: true,
            drive_id: String::new(),
            cloud_monitor_path: String::new(),
            cloud_monitor_folder_id: String::new(),
            local_mount_root: String::new(),
            strm_output_dir: strm_root.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 2,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Local,
            cloud_link_type: CloudLinkType::Cd2,
            cloud_base_url: String::new(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: false,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            max_meta_size_mb: 10,
            oversized_meta_approval_enabled: false,
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: String::new(),
            enable_paired_orphan_gc: false,
            protect_subtitles_on_delete: false,
            clean_empty_folders: false,
            direct_folder_delete_fastpath: false,
            circuit_breaker_enabled: false,
            max_delete_count: 100,
            max_delete_ratio: 0.5,
            last_run_at: None,
            last_status: String::new(),
        };

        let guard = coord.try_lock_strm_dir(&strm_root).unwrap();
        assert!(coord.spawn_startup_strm_artifact_cleanup(vec![task]));
        tokio::task::yield_now().await;
        assert!(
            orphan_tmp.exists(),
            "background cleanup must wait for strm_dir_locks before removing temp files"
        );

        drop(guard);
        assert!(coord.drain_background_tasks(Duration::from_secs(5)).await);
        assert!(!orphan_tmp.exists());
        coord.shutdown_log_writer().await;
    }

    #[test]
    fn test_compact_meta_stage_dir_name_preserves_prefix_and_short_suffix() {
        let name = compact_meta_stage_dir_name();
        assert!(name.starts_with(META_STAGE_DIR_PREFIX));
        assert_eq!(
            name.len(),
            META_STAGE_DIR_PREFIX.len() + 10,
            "stage dir name should use compact 10-hex suffix"
        );
        let hex = &name[META_STAGE_DIR_PREFIX.len()..];
        assert!(hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    }

    #[test]
    fn test_move_staged_file_skips_deleted_parent_without_recreating() {
        let tmp = tempfile::tempdir().unwrap();
        let stage_dir = tmp.path().join(".strmflow_stage_test");
        std::fs::create_dir_all(&stage_dir).unwrap();
        let staged_src = stage_dir.join("000000.stage");
        std::fs::write(&staged_src, b"<nfo/>").unwrap();

        let missing_parent = tmp.path().join("DeletedShow");
        let final_dst = missing_parent.join("show.nfo");

        let outcome = move_staged_file(&staged_src, &final_dst, true, None).unwrap();
        assert_eq!(outcome, StagedMoveOutcome::SkippedDeletedParent);
        assert!(!missing_parent.exists());
        assert!(!final_dst.exists());

        // When `require_existing_parent == false`, missing parents are created and the file moves.
        let outcome = move_staged_file(&staged_src, &final_dst, false, None).unwrap();
        assert_eq!(outcome, StagedMoveOutcome::Moved);
        assert_eq!(std::fs::read(&final_dst).unwrap(), b"<nfo/>");
    }

    #[cfg(windows)]
    #[test]
    fn test_windows_long_path_move_staged_file() {
        let tmp = tempfile::tempdir().unwrap();
        let mut deep = tmp.path().to_path_buf();
        for i in 0..6 {
            deep.push(format!("stage_dir_{}_{}", i, "m".repeat(42)));
        }
        let stage_dir = deep.join(compact_meta_stage_dir_name());
        std::fs::create_dir_all(crate::path_utils::to_windows_io_path(&stage_dir)).unwrap();

        let staged_src = stage_dir.join("000000.stage");
        let final_dst = deep.join("final_long_metadata_poster.nfo");
        assert!(final_dst.to_string_lossy().encode_utf16().count() > 260);
        std::fs::write(
            crate::path_utils::to_windows_io_path(&staged_src),
            b"<nfo/>",
        )
        .unwrap();

        move_staged_file(&staged_src, &final_dst, false, None).unwrap();
        assert_eq!(
            std::fs::read(crate::path_utils::to_windows_io_path(&final_dst)).unwrap(),
            b"<nfo/>"
        );
        remove_stage_dir_with_retry(&stage_dir);
        assert!(!crate::path_utils::to_windows_io_path(&stage_dir).exists());
    }

    #[tokio::test]
    async fn test_stage_dir_guard_drop_inside_tokio_runtime_cleans_dir_async() {
        let tmp = tempfile::tempdir().unwrap();
        let stage_dir = tmp.path().join(compact_meta_stage_dir_name());
        std::fs::create_dir_all(&stage_dir).unwrap();
        std::fs::write(stage_dir.join("000001.stage"), b"staged-payload").unwrap();

        {
            let _guard = StageDirGuard::new(stage_dir.clone());
        }

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
        while stage_dir.exists() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        }
        assert!(
            !stage_dir.exists(),
            "StageDirGuard drop inside Tokio runtime must offload and remove staging dir"
        );
    }
}
