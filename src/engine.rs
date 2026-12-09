use crate::db::{BlockingReadDb, BlockingWriteDb, Database};
use crate::gdrive::{DriveChangeEntry, GoogleDriveHub, PoolErrorKind};
use crate::integrations::{
    is_strict_descendant_path, norm_slash_path, IntegrationDispatcher, RcloneRefreshHint,
};
use crate::logging::{
    AsyncLogWriter, LogFilterReloader, LogWriteEntry, LOG_WRITER_CHANNEL_CAPACITY,
};
use crate::metadata::*;
use crate::models::*;
use crate::strm::*;
use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use parking_lot::{Mutex, RwLock};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, Semaphore};
use uuid::Uuid;
use walkdir::WalkDir;

pub struct JobControl {
    cancelled: AtomicBool,
    paused: AtomicBool,
    notify: tokio::sync::Notify,
    timing: Mutex<(u64, Option<Instant>)>,
    children: Mutex<Vec<Weak<JobControl>>>,
}

impl JobControl {
    pub fn new() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            notify: tokio::sync::Notify::new(),
            timing: Mutex::new((0, Some(Instant::now()))),
            children: Mutex::new(Vec::new()),
        }
    }

    /// Registers a child `JobControl` so that cancelling `self` immediately cancels `child`.
    /// If `self` is already cancelled, `child` is cancelled immediately with no TOCTOU gap.
    pub fn link_child(&self, child: &Arc<JobControl>) {
        {
            let mut guard = self.children.lock();
            guard.retain(|w| w.strong_count() > 0);
            guard.push(Arc::downgrade(child));
        }
        if self.is_cancelled() {
            child.cancel();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
        let mut t = self.timing.lock();
        if let Some(since) = t.1.take() {
            t.0 += since.elapsed().as_secs();
        }
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
        let mut t = self.timing.lock();
        if t.1.is_none() {
            t.1 = Some(Instant::now());
        }
        drop(t);
        self.notify.notify_waiters();
    }

    pub fn cancel(&self) {
        let was_cancelled = self.cancelled.swap(true, Ordering::SeqCst);
        self.paused.store(false, Ordering::SeqCst);
        self.notify.notify_waiters();
        if !was_cancelled {
            let children: Vec<Arc<JobControl>> = {
                let mut guard = self.children.lock();
                guard.retain(|w| w.strong_count() > 0);
                guard.iter().filter_map(|w| w.upgrade()).collect()
            };
            for child in children {
                child.cancel();
            }
        }
    }

    pub fn elapsed_seconds(&self) -> u64 {
        let t = self.timing.lock();
        t.0 + t.1.map(|s| s.elapsed().as_secs()).unwrap_or(0)
    }

    /// Resolves as soon as this job is cancelled.
    pub async fn cancelled(&self) {
        loop {
            if self.cancelled.load(Ordering::SeqCst) {
                return;
            }
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.cancelled.load(Ordering::SeqCst) {
                return;
            }
            notified.await;
        }
    }

    /// Parks cleanly while paused; returns `true` if cancelled, `false` if safe to proceed.
    pub async fn wait_if_paused_or_cancelled(&self) -> bool {
        loop {
            if self.cancelled.load(Ordering::SeqCst) {
                return true;
            }
            if !self.paused.load(Ordering::SeqCst) {
                return self.cancelled.load(Ordering::SeqCst);
            }
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.cancelled.load(Ordering::SeqCst) {
                return true;
            }
            if !self.paused.load(Ordering::SeqCst) {
                return self.cancelled.load(Ordering::SeqCst);
            }
            notified.await;
        }
    }
}

#[derive(Default)]
struct ActiveJobsState {
    jobs: Vec<ActiveJob>,
    controls: HashMap<String, Arc<JobControl>>,
}

#[derive(Clone)]
pub(crate) struct AdaptiveSlotLimiter {
    active_conc: Arc<AtomicUsize>,
    inflight: Arc<AtomicUsize>,
    rl_streak: Arc<AtomicUsize>,
    slot_notify: Arc<tokio::sync::Notify>,
}

pub(crate) struct SlotGuard {
    inflight: Arc<AtomicUsize>,
    slot_notify: Arc<tokio::sync::Notify>,
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        self.inflight.fetch_sub(1, Ordering::Release);
        self.slot_notify.notify_one();
    }
}

impl AdaptiveSlotLimiter {
    pub(crate) fn new(initial_concurrency: usize) -> Self {
        Self {
            active_conc: Arc::new(AtomicUsize::new(initial_concurrency.max(1))),
            inflight: Arc::new(AtomicUsize::new(0)),
            rl_streak: Arc::new(AtomicUsize::new(0)),
            slot_notify: Arc::new(tokio::sync::Notify::new()),
        }
    }

    pub(crate) fn current_cap(&self) -> usize {
        self.active_conc.load(Ordering::Relaxed).max(1)
    }

    #[cfg(test)]
    pub(crate) fn inflight(&self) -> usize {
        self.inflight.load(Ordering::Acquire)
    }

    /// Acquires a concurrency slot, parking while at capacity or paused.
    /// Returns `None` if `ctrl` is cancelled before a slot is acquired.
    pub(crate) async fn acquire(&self, ctrl: &JobControl) -> Option<SlotGuard> {
        loop {
            if ctrl.wait_if_paused_or_cancelled().await {
                return None;
            }
            let notified = self.slot_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();

            let cur_cap = self.active_conc.load(Ordering::Relaxed).max(1);
            let cur_in = self.inflight.load(Ordering::Acquire);
            if cur_in < cur_cap {
                if self
                    .inflight
                    .compare_exchange(cur_in, cur_in + 1, Ordering::AcqRel, Ordering::Relaxed)
                    .is_ok()
                {
                    return Some(SlotGuard {
                        inflight: self.inflight.clone(),
                        slot_notify: self.slot_notify.clone(),
                    });
                }
                continue;
            }
            tokio::select! {
                _ = notified => {}
                _ = ctrl.cancelled() => return None,
                _ = tokio::time::sleep(Duration::from_millis(250)) => {}
            }
        }
    }

    pub(crate) fn record_success(&self) {
        self.rl_streak.store(0, Ordering::Relaxed);
    }

    /// Records a 429 rate-limit error. After 2 consecutive 429s, halves concurrency down to a floor of 2.
    /// Returns `Some((prev, next))` when concurrency was reduced.
    pub(crate) fn record_rate_limit(&self) -> Option<(usize, usize)> {
        let streak = self.rl_streak.fetch_add(1, Ordering::Relaxed) + 1;
        if streak >= 2 {
            self.rl_streak.store(0, Ordering::Relaxed);
            let prev = self.active_conc.load(Ordering::Relaxed);
            if prev > 2 {
                let next = (prev / 2).max(2);
                if self
                    .active_conc
                    .compare_exchange(prev, next, Ordering::AcqRel, Ordering::Relaxed)
                    .is_ok()
                {
                    return Some((prev, next));
                }
            }
        }
        None
    }
}

pub const DEFAULT_WORKFLOW_EXECUTION_CONCURRENCY: usize = 16;

#[derive(Debug, Clone)]
struct LoggingRuntimeState {
    config: LoggingConfig,
    validated_log_dir: Result<PathBuf, String>,
}

#[derive(Clone)]
pub struct SyncCoordinator {
    pub db: Database,
    pub gdrive: GoogleDriveHub,
    pub dispatcher: IntegrationDispatcher,
    pub log_tx: broadcast::Sender<RealtimeLogEvent>,
    pub log_ring: Arc<Mutex<VecDeque<RealtimeLogEvent>>>,
    log_seq: Arc<AtomicU64>,
    log_writer: AsyncLogWriter,
    logging_state: Arc<RwLock<LoggingRuntimeState>>,
    log_dir_warning_emitted: Arc<AtomicBool>,
    log_filter_reloader: Arc<Mutex<Option<LogFilterReloader>>>,
    pub started_at: Instant,
    drive_locks: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    drive_maintenance_locks: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    drive_incremental_locks: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    strm_dir_locks: StrmDirLockManager,
    active_jobs: Arc<Mutex<ActiveJobsState>>,
    running_workflows: Arc<Mutex<HashSet<String>>>,
    workflow_semaphore: Arc<Semaphore>,
    drain_notify: Arc<tokio::sync::Notify>,
    pub allowed_local_roots: Vec<PathBuf>,
}

pub struct ActiveJobGuard {
    id: String,
    kind: String,
    state: Arc<Mutex<ActiveJobsState>>,
    control: Arc<JobControl>,
    drain_notify: Arc<tokio::sync::Notify>,
}

impl ActiveJobGuard {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn control(&self) -> Arc<JobControl> {
        self.control.clone()
    }
}

impl Drop for ActiveJobGuard {
    fn drop(&mut self) {
        self.control.cancel();
        {
            let mut state = self.state.lock();
            state.jobs.retain(|j| j.id != self.id);
            state.controls.remove(&self.id);
        }
        self.drain_notify.notify_waiters();
        crate::metrics::dec_active_job(&self.kind);
    }
}

async fn lock_mutex_cancellable<'a>(
    mutex: &'a tokio::sync::Mutex<()>,
    ctrl: Option<&JobControl>,
) -> Result<tokio::sync::MutexGuard<'a, ()>> {
    if let Some(c) = ctrl {
        if c.is_cancelled() {
            bail!("任务已取消");
        }
        tokio::select! {
            biased;
            _ = c.cancelled() => bail!("任务已取消"),
            guard = mutex.lock() => Ok(guard),
        }
    } else {
        Ok(mutex.lock().await)
    }
}

async fn lock_mutex_owned_cancellable(
    mutex: Arc<tokio::sync::Mutex<()>>,
    ctrl: Option<&JobControl>,
) -> Result<tokio::sync::OwnedMutexGuard<()>> {
    if let Some(c) = ctrl {
        if c.is_cancelled() {
            bail!("任务已取消");
        }
        tokio::select! {
            biased;
            _ = c.cancelled() => bail!("任务已取消"),
            guard = mutex.lock_owned() => Ok(guard),
        }
    } else {
        Ok(mutex.lock_owned().await)
    }
}

/// Path-prefix-aware async directory lock manager for `strm_dir_locks`.
///
/// Acquires an entire set of normalized directory paths atomically (eliminating AB-BA deadlocks
/// across multi-root tasks), serializes overlapping parent/child subtrees (e.g. `/Media/strm` vs
/// `/Media/strm/sub`), allows disjoint sibling paths (e.g. `/Media/strm` vs `/Media/strm2`) to
/// execute concurrently, and supports cooperative `JobControl` cancellation.
#[derive(Clone, Default)]
struct StrmDirLockManager {
    active: Arc<Mutex<Vec<String>>>,
    notify: Arc<tokio::sync::Notify>,
}

struct StrmDirLockGuard {
    manager: StrmDirLockManager,
    keys: Vec<String>,
}

impl Drop for StrmDirLockGuard {
    fn drop(&mut self) {
        if self.keys.is_empty() {
            return;
        }
        {
            let mut active = self.manager.active.lock();
            for key in &self.keys {
                if let Some(pos) = active.iter().position(|existing| existing == key) {
                    active.swap_remove(pos);
                }
            }
        }
        self.manager.notify.notify_waiters();
    }
}

impl StrmDirLockManager {
    fn new() -> Self {
        Self {
            active: Arc::new(Mutex::new(Vec::new())),
            notify: Arc::new(tokio::sync::Notify::new()),
        }
    }

    fn paths_overlap(a: &str, b: &str) -> bool {
        if a == b {
            return true;
        }
        let is_ancestor = |parent: &str, child: &str| -> bool {
            if parent == "/" {
                child.starts_with('/')
            } else if parent.ends_with('/') {
                child.starts_with(parent)
            } else {
                child.len() > parent.len()
                    && child.starts_with(parent)
                    && child.as_bytes()[parent.len()] == b'/'
            }
        };
        is_ancestor(a, b) || is_ancestor(b, a)
    }

    fn canonical_lock_keys(dirs: &[PathBuf]) -> Vec<String> {
        let mut raw_keys: Vec<String> = dirs
            .iter()
            .map(|d| SyncCoordinator::normalize_strm_dir_key(d))
            .filter(|k| !k.is_empty())
            .collect();
        raw_keys.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
        raw_keys.dedup();
        let mut minimal: Vec<String> = Vec::with_capacity(raw_keys.len());
        for key in raw_keys {
            if !minimal.iter().any(|parent| Self::paths_overlap(parent, &key)) {
                minimal.push(key);
            }
        }
        minimal
    }

    #[cfg(test)]
    fn try_lock_dirs(&self, dirs: &[PathBuf]) -> Option<StrmDirLockGuard> {
        let keys = Self::canonical_lock_keys(dirs);
        if keys.is_empty() {
            return Some(StrmDirLockGuard {
                manager: self.clone(),
                keys,
            });
        }
        let mut active = self.active.lock();
        if keys
            .iter()
            .any(|k| active.iter().any(|held| Self::paths_overlap(k, held)))
        {
            return None;
        }
        active.extend(keys.iter().cloned());
        Some(StrmDirLockGuard {
            manager: self.clone(),
            keys,
        })
    }

    async fn lock_dirs_cancellable(
        &self,
        dirs: &[PathBuf],
        ctrl: Option<&JobControl>,
    ) -> Result<StrmDirLockGuard> {
        let keys = Self::canonical_lock_keys(dirs);
        if keys.is_empty() {
            if let Some(c) = ctrl {
                if c.is_cancelled() {
                    bail!("任务已取消");
                }
            }
            return Ok(StrmDirLockGuard {
                manager: self.clone(),
                keys,
            });
        }
        loop {
            if let Some(c) = ctrl {
                if c.is_cancelled() {
                    bail!("任务已取消");
                }
            }
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let mut active = self.active.lock();
                if !keys
                    .iter()
                    .any(|k| active.iter().any(|held| Self::paths_overlap(k, held)))
                {
                    active.extend(keys.iter().cloned());
                    return Ok(StrmDirLockGuard {
                        manager: self.clone(),
                        keys,
                    });
                }
            }
            if let Some(c) = ctrl {
                tokio::select! {
                    biased;
                    _ = c.cancelled() => bail!("任务已取消"),
                    _ = notified => {}
                }
            } else {
                notified.await;
            }
        }
    }
}

/// Pre-snapshotted SQLite/overlay data captured under `drive_locks` before `apply_changes_to_task_with_pool`
/// runs unlocked disk/metadata I/O, preventing races against concurrent `replace_drive_tree` commits.
#[derive(Default)]
struct IncrementalApplySnapshot {
    dir_subtrees: HashMap<String, Vec<(CloudNode, String)>>,
    surviving_siblings: HashMap<(String, String, String), bool>,
}

#[derive(Debug, Clone)]
struct ResolvedCloudChange {
    file_id: String,
    is_dir: bool,
    old_path: Option<String>,
    new_path: Option<String>,
    old_parent_id: String,
    old_name: String,
    old_md5: String,
    old_size: i64,
    new_node: Option<CloudNode>,
    #[allow(dead_code)]
    deleted_subtree_files: usize,
}

struct TreeRebuildOutcome {
    drive: DriveRecord,
    token_before: String,
    window_change_count: usize,
    needs_reconcile: bool,
    rclone_hints: Vec<RcloneRefreshHint>,
    changed_paths: Vec<String>,
    has_unresolved_delete: bool,
    pending_window_token: Option<String>,
    deferred_window_changes: Vec<DriveChangeEntry>,
}

#[derive(Debug, Clone)]
struct PendingBroadcast {
    event_kind: String,
    title: String,
    body: String,
}

#[derive(Debug, Clone)]
struct PendingTaskDownstream {
    cfg: AppConfig,
    task_name: String,
    drive_id: String,
    protected_roots: Vec<String>,
    downstream_events: Vec<DownstreamChangeEvent>,
    summary_title: String,
    broadcast_event: String,
    broadcast_title: String,
    stats: SyncExecutionStats,
    extra_broadcasts: Vec<PendingBroadcast>,
}

/// In-memory view of staged incremental mutations applied on top of SQLite `gd_nodes`.
/// Allows path resolution, subtree listing, and surviving-sibling checks to run identically
/// for both `dry_run` and real runs BEFORE committing to SQLite atomically with `start_page_token`.
#[derive(Debug, Default, Clone)]
pub(crate) struct StagedTreeOverlay {
    pub(crate) upserted: HashMap<String, CloudNode>,
    upserted_by_parent_name: HashMap<(String, String, String), HashSet<String>>,
    resolved_paths: HashMap<String, Option<String>>,
    pub(crate) deleted_dir_ids: Vec<String>,
    pub(crate) deleted_file_ids: Vec<String>,
    pub(crate) deleted_id_set: HashSet<String>,
}

impl StagedTreeOverlay {
    fn index_upserted_node(&mut self, node: &CloudNode) {
        if node.trashed || node.parent_id.is_empty() || node.name.is_empty() {
            return;
        }
        self.upserted_by_parent_name
            .entry((
                node.drive_id.clone(),
                node.parent_id.clone(),
                node.name.clone(),
            ))
            .or_default()
            .insert(node.id.clone());
    }

    fn unindex_upserted_node(&mut self, node: &CloudNode) {
        if node.parent_id.is_empty() || node.name.is_empty() {
            return;
        }
        let key = (
            node.drive_id.clone(),
            node.parent_id.clone(),
            node.name.clone(),
        );
        if let Some(bucket) = self.upserted_by_parent_name.get_mut(&key) {
            bucket.remove(&node.id);
            if bucket.is_empty() {
                self.upserted_by_parent_name.remove(&key);
            }
        }
    }

    pub(crate) fn upsert(&mut self, node: CloudNode) {
        self.deleted_id_set.remove(&node.id);
        let id = node.id.clone();
        let is_dir = node.is_dir;
        self.index_upserted_node(&node);
        let prev = self.upserted.insert(id.clone(), node);
        let prev_was_dir = prev.as_ref().map(|p| p.is_dir).unwrap_or(false);
        if let Some(old) = prev {
            // Re-index if key changed or node became trashed
            if old.drive_id != self.upserted[&id].drive_id
                || old.parent_id != self.upserted[&id].parent_id
                || old.name != self.upserted[&id].name
                || self.upserted[&id].trashed
            {
                self.unindex_upserted_node(&old);
            }
        }
        if !self.resolved_paths.is_empty() {
            if is_dir || prev_was_dir {
                self.resolved_paths.clear();
            } else {
                self.resolved_paths.remove(&id);
            }
        }
    }

    /// Inserts a missing ancestor directory fetched during Pass 2 orphan backfill.
    /// Because the ancestor was previously absent from both SQLite and the overlay, no
    /// already-resolved `Some(...)` path can depend on it; only `None` (unresolved orphan)
    /// cache entries need to be invalidated.
    pub(crate) fn upsert_backfilled_ancestor(&mut self, node: CloudNode) {
        self.deleted_id_set.remove(&node.id);
        let id = node.id.clone();
        self.index_upserted_node(&node);
        if let Some(old) = self.upserted.insert(id.clone(), node) {
            if old.drive_id != self.upserted[&id].drive_id
                || old.parent_id != self.upserted[&id].parent_id
                || old.name != self.upserted[&id].name
                || self.upserted[&id].trashed
            {
                self.unindex_upserted_node(&old);
            }
        }
        if !self.resolved_paths.is_empty() {
            self.resolved_paths.retain(|_, v| v.is_some());
        }
    }

    pub(crate) fn mark_deleted_file(&mut self, file_id: String) {
        if let Some(old) = self.upserted.remove(&file_id) {
            self.unindex_upserted_node(&old);
        }
        self.resolved_paths.remove(&file_id);
        self.deleted_id_set.insert(file_id.clone());
        self.deleted_file_ids.push(file_id);
    }

    pub(crate) fn mark_deleted_dir(&mut self, folder_id: String) {
        if let Some(old) = self.upserted.remove(&folder_id) {
            self.unindex_upserted_node(&old);
        }
        if !self.resolved_paths.is_empty() {
            match self.resolved_paths.remove(&folder_id) {
                Some(Some(dir_path)) => {
                    let prefix = format!("{}/", dir_path);
                    self.resolved_paths.retain(|_, v| match v {
                        Some(p) => p != &dir_path && !p.starts_with(&prefix),
                        None => true,
                    });
                }
                _ => {
                    self.resolved_paths.clear();
                }
            }
        }
        self.deleted_id_set.insert(folder_id.clone());
        self.deleted_dir_ids.push(folder_id);
    }

    fn get_effective_node(&self, db: &BlockingReadDb, id: &str) -> Result<Option<CloudNode>> {
        if self.deleted_id_set.contains(id) {
            return Ok(None);
        }
        if let Some(n) = self.upserted.get(id) {
            return Ok(if n.trashed { None } else { Some(n.clone()) });
        }
        match db.get_node(id)? {
            Some(n) if !n.trashed => Ok(Some(n)),
            _ => Ok(None),
        }
    }

    pub(crate) fn resolve_node_path(&self, db: &BlockingReadDb, id: &str) -> Result<Option<String>> {
        if let Some(cached) = self.resolved_paths.get(id) {
            return Ok(cached.clone());
        }
        let mut parts = Vec::new();
        let mut cur = id.to_string();
        let mut visited = HashSet::new();
        while !cur.is_empty() {
            if let Some(cached) = self.resolved_paths.get(&cur) {
                return Ok(cached.as_ref().map(|base| {
                    if parts.is_empty() {
                        base.clone()
                    } else {
                        parts.reverse();
                        format!("{}/{}", base, parts.join("/"))
                    }
                }));
            }
            if !visited.insert(cur.clone()) {
                return Ok(None);
            }
            let Some(node) = self.get_effective_node(db, &cur)? else {
                return Ok(None);
            };
            parts.push(Database::sanitize_drive_segment(&node.name));
            if node.parent_id.is_empty() || node.id == node.drive_id {
                parts.reverse();
                return Ok(Some(format!("/{}", parts.join("/"))));
            }
            cur = node.parent_id;
        }
        Ok(None)
    }

    pub(crate) fn resolve_node_path_cached(
        &mut self,
        db: &BlockingReadDb,
        id: &str,
    ) -> Result<Option<String>> {
        if id.is_empty() {
            return Ok(None);
        }
        if let Some(cached) = self.resolved_paths.get(id) {
            return Ok(cached.clone());
        }
        let mut chain: Vec<(String, String)> = Vec::new();
        let mut cur = id.to_string();
        let mut visited = HashSet::new();
        let base_path: Option<String> = loop {
            if let Some(cached) = self.resolved_paths.get(&cur) {
                break cached.clone();
            }
            if !visited.insert(cur.clone()) {
                break None;
            }
            let Some(node) = self.get_effective_node(db, &cur)? else {
                self.resolved_paths.insert(cur, None);
                break None;
            };
            let seg = Database::sanitize_drive_segment(&node.name);
            if node.parent_id.is_empty() || node.id == node.drive_id {
                let root_path = format!("/{}", seg);
                self.resolved_paths.insert(node.id, Some(root_path.clone()));
                break Some(root_path);
            }
            chain.push((node.id, seg));
            cur = node.parent_id;
        };

        match base_path {
            Some(mut acc) => {
                for (nid, seg) in chain.into_iter().rev() {
                    acc = format!("{}/{}", acc, seg);
                    self.resolved_paths.insert(nid, Some(acc.clone()));
                }
                Ok(Some(acc))
            }
            None => {
                for (nid, _) in chain {
                    self.resolved_paths.insert(nid, None);
                }
                Ok(None)
            }
        }
    }

    pub(crate) fn resolve_node_paths_batch_cached(
        &mut self,
        db: &BlockingReadDb,
        ids: &[Option<String>],
    ) -> Result<Vec<Option<String>>> {
        let mut out = Vec::with_capacity(ids.len());
        for maybe_id in ids {
            let path = match maybe_id {
                Some(id) => self.resolve_node_path_cached(db, id)?,
                None => None,
            };
            out.push(path);
        }
        Ok(out)
    }

    /// Walks ancestors from `start_parent_id` inside a single blocking DB session and returns the
    /// first missing ancestor ID that needs to be fetched from Google Drive, or `None` if the
    /// chain reaches the drive root / a cycle / a previously failed parent / `max_hops`.
    pub(crate) fn find_first_missing_ancestor(
        &self,
        db: &BlockingReadDb,
        drive_id: &str,
        start_parent_id: &str,
        max_hops: usize,
        failed_parent_ids: &HashSet<String>,
    ) -> Result<(Option<String>, usize)> {
        let mut cur_pid = start_parent_id.to_string();
        let mut hops = 0usize;
        let mut visited = HashSet::new();
        while !cur_pid.is_empty() && cur_pid != drive_id && hops < max_hops {
            if !visited.insert(cur_pid.clone()) || failed_parent_ids.contains(&cur_pid) {
                return Ok((None, hops));
            }
            if let Some(existing) = self.get_effective_node(db, &cur_pid)? {
                cur_pid = existing.parent_id;
                hops += 1;
                continue;
            }
            if self.upserted.contains_key(&cur_pid) || db.get_node(&cur_pid)?.is_some() {
                // Present in overlay or DB as trashed/deleted: do not backfill.
                return Ok((None, hops));
            }
            return Ok((Some(cur_pid), hops));
        }
        Ok((None, hops))
    }

    pub(crate) fn find_surviving_sibling(
        &self,
        db: &BlockingReadDb,
        drive_id: &str,
        parent_id: &str,
        name: &str,
        excluded_id: &str,
    ) -> Result<bool> {
        if parent_id.is_empty() || name.is_empty() {
            return Ok(false);
        }
        // Check newly upserted/moved-in alive siblings first via O(1) secondary index
        let key = (
            drive_id.to_string(),
            parent_id.to_string(),
            name.to_string(),
        );
        if let Some(candidates) = self.upserted_by_parent_name.get(&key) {
            for id in candidates {
                if id != excluded_id && !self.deleted_id_set.contains(id) {
                    if let Some(n) = self.upserted.get(id) {
                        if !n.trashed {
                            return Ok(true);
                        }
                    }
                }
            }
        }
        // Check existing DB siblings that were NOT deleted or moved/renamed away in this batch
        for n in db.list_siblings_by_name(drive_id, parent_id, name)? {
            if n.id == excluded_id || self.deleted_id_set.contains(&n.id) {
                continue;
            }
            if let Some(updated) = self.upserted.get(&n.id) {
                if updated.trashed
                    || updated.parent_id != parent_id
                    || updated.name != name
                {
                    continue;
                }
            }
            // Ensure ancestor wasn't deleted as a whole folder in this batch
            if self.resolve_node_path(db, &n.id)?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn list_subtree_files_with_rel_path(
        &self,
        db: &BlockingReadDb,
        drive_id: &str,
        root_folder_id: &str,
    ) -> Result<Vec<(CloudNode, String)>> {
        // Pre-index overlay upserts by parent_id for O(1) lookup per folder
        let mut upserted_by_parent: HashMap<&str, Vec<&CloudNode>> = HashMap::new();
        for n in self.upserted.values() {
            if n.drive_id == drive_id && !n.trashed && !self.deleted_id_set.contains(&n.id) {
                upserted_by_parent
                    .entry(n.parent_id.as_str())
                    .or_default()
                    .push(n);
            }
        }

        let mut out = Vec::new();
        let mut queue: Vec<(String, String)> = vec![(root_folder_id.to_string(), String::new())];
        let mut visited_dirs: HashSet<String> = HashSet::new();
        visited_dirs.insert(root_folder_id.to_string());

        while let Some((dir_id, prefix)) = queue.pop() {
            let mut children: HashMap<String, CloudNode> = HashMap::new();
            for db_child in db.list_direct_children_alive(drive_id, &dir_id)? {
                if self.deleted_id_set.contains(&db_child.id) {
                    continue;
                }
                if let Some(ov) = self.upserted.get(&db_child.id) {
                    if !ov.trashed && ov.parent_id == dir_id {
                        children.insert(ov.id.clone(), ov.clone());
                    }
                    // Otherwise it was moved to another parent or trashed
                } else {
                    children.insert(db_child.id.clone(), db_child);
                }
            }
            if let Some(ov_list) = upserted_by_parent.get(dir_id.as_str()) {
                for ov in ov_list {
                    children.insert(ov.id.clone(), (*ov).clone());
                }
            }

            for child in children.into_values() {
                let seg = Database::sanitize_drive_segment(&child.name);
                let rel = if prefix.is_empty() {
                    seg
                } else {
                    format!("{}/{}", prefix, seg)
                };
                if child.is_dir {
                    if visited_dirs.insert(child.id.clone()) {
                        queue.push((child.id.clone(), rel.clone()));
                    }
                }
                out.push((child, rel));
            }
        }
        Ok(out)
    }

    pub(crate) fn find_folder_id_by_path(
        &self,
        db: &BlockingReadDb,
        drive_id: &str,
        cloud_path: &str,
    ) -> Result<Option<String>> {
        let trimmed = cloud_path.trim().trim_matches('/');
        if trimmed.is_empty() {
            return Ok(Some(drive_id.to_string()));
        }
        let segments: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
        let Some(root_node) = self.get_effective_node(db, drive_id)? else {
            return Ok(None);
        };
        let mut idx = 0;
        if !segments.is_empty() && segments[0] == root_node.name {
            idx = 1;
        }
        let mut cur_id = drive_id.to_string();
        for seg in &segments[idx..] {
            let mut found: Option<String> = None;
            for ov in self.upserted.values() {
                if ov.drive_id == drive_id
                    && ov.parent_id == cur_id
                    && ov.is_dir
                    && !ov.trashed
                    && !self.deleted_id_set.contains(&ov.id)
                    && (ov.name == *seg || Database::sanitize_drive_segment(&ov.name) == *seg)
                {
                    found = Some(ov.id.clone());
                    break;
                }
            }
            if found.is_none() {
                for db_child in db.list_direct_children_alive(drive_id, &cur_id)? {
                    if self.deleted_id_set.contains(&db_child.id) {
                        continue;
                    }
                    if let Some(ov) = self.upserted.get(&db_child.id) {
                        if ov.trashed || ov.parent_id != cur_id || !ov.is_dir {
                            continue;
                        }
                        if ov.name == *seg || Database::sanitize_drive_segment(&ov.name) == *seg {
                            found = Some(ov.id.clone());
                            break;
                        }
                    } else if db_child.is_dir
                        && (db_child.name == *seg
                            || Database::sanitize_drive_segment(&db_child.name) == *seg)
                    {
                        found = Some(db_child.id);
                        break;
                    }
                }
            }
            match found {
                Some(nid) => cur_id = nid,
                None => return Ok(None),
            }
        }
        Ok(Some(cur_id))
    }

    pub(crate) fn ordered_upserts(&self) -> Vec<CloudNode> {
        let mut v: Vec<CloudNode> = self.upserted.values().cloned().collect();
        // Directories first so parent rows exist before children
        v.sort_by_key(|n| !n.is_dir);
        v
    }
}

pub(crate) fn is_pure_attribute_touch(
    is_dir: bool,
    old_path: Option<&str>,
    new_path: Option<&str>,
    old_md5: &str,
    old_size: i64,
    new_node: Option<&CloudNode>,
) -> bool {
    let (Some(op), Some(np)) = (old_path, new_path) else {
        return false;
    };
    if op != np {
        return false;
    }
    if is_dir {
        return true;
    }
    if let Some(node) = new_node {
        node.size == old_size
            && (node.md5_checksum == old_md5
                || (node.md5_checksum.is_empty() && old_md5.is_empty()))
    } else {
        false
    }
}

pub(crate) fn should_use_sync_rclone_barrier(tasks: &[SyncTask], cfg: &AppConfig) -> bool {
    let has_local_consumer = tasks.iter().any(|t| {
        t.strm_mode == StrmMode::Local || t.meta_download_source == MetaDownloadSource::LocalMount
    });
    if has_local_consumer {
        return true;
    }
    let has_rclone = cfg
        .rclone_targets
        .iter()
        .any(|t| t.enabled && !t.host.trim().is_empty());
    if !has_rclone {
        return false;
    }
    let has_downstream_consumer = cfg
        .outbound_webhooks
        .iter()
        .any(|w| w.enabled && !w.url.trim().is_empty())
        || cfg
            .emby_servers
            .iter()
            .any(|e| e.enabled && !e.host.trim().is_empty());
    has_downstream_consumer
}

struct PendingMetaDl {
    node: CloudNode,
    full_cp: String,
    rel_path: String,
    dst: PathBuf,
    local_mount_root: String,
    use_local_mount: bool,
    is_overwrite: bool,
}

#[derive(Clone)]
struct ResolvedReadPool {
    accounts: Arc<Vec<GoogleAccount>>,
    pool_key: String,
    strategy: PoolScheduleStrategy,
    cooldown_base_secs: u64,
}

struct MetaDownloadBatchOutcome {
    was_cancelled: bool,
    downloaded: usize,
    events: Vec<Option<DownstreamChangeEvent>>,
    errors: Vec<String>,
}

impl SyncCoordinator {
    pub fn new(db: Database, gdrive: GoogleDriveHub, dispatcher: IntegrationDispatcher) -> Self {
        let (log_tx, _) = broadcast::channel(512);
        let initial_logging = db
            .load_config()
            .map(|c| c.logging)
            .unwrap_or_default();
        let log_writer = AsyncLogWriter::spawn(LOG_WRITER_CHANNEL_CAPACITY);
        let coord = Self {
            db,
            gdrive,
            dispatcher,
            log_tx,
            log_ring: Arc::new(Mutex::new(VecDeque::with_capacity(600))),
            log_seq: Arc::new(AtomicU64::new(1)),
            log_writer,
            logging_state: Arc::new(RwLock::new(LoggingRuntimeState {
                config: initial_logging,
                validated_log_dir: Err("uninitialized".to_string()),
            })),
            log_dir_warning_emitted: Arc::new(AtomicBool::new(false)),
            log_filter_reloader: Arc::new(Mutex::new(None)),
            started_at: Instant::now(),
            drive_locks: Arc::new(Mutex::new(HashMap::new())),
            drive_maintenance_locks: Arc::new(Mutex::new(HashMap::new())),
            drive_incremental_locks: Arc::new(Mutex::new(HashMap::new())),
            strm_dir_locks: StrmDirLockManager::new(),
            active_jobs: Arc::new(Mutex::new(ActiveJobsState::default())),
            running_workflows: Arc::new(Mutex::new(HashSet::new())),
            workflow_semaphore: Arc::new(Semaphore::new(DEFAULT_WORKFLOW_EXECUTION_CONCURRENCY)),
            drain_notify: Arc::new(tokio::sync::Notify::new()),
            allowed_local_roots: Vec::new(),
        };
        coord.refresh_validated_log_dir();
        coord
    }

    pub fn with_allowed_local_roots(mut self, roots: Vec<PathBuf>) -> Self {
        self.allowed_local_roots = roots;
        self.refresh_validated_log_dir();
        self
    }

    pub fn refresh_validated_log_dir(&self) {
        let raw_log_dir = self.logging_state.read().config.log_dir.clone();
        let validated = crate::filemanager::validate_log_dir(self, &raw_log_dir)
            .map_err(|e| e.to_string());
        {
            let mut guard = self.logging_state.write();
            if guard.config.log_dir == raw_log_dir {
                guard.validated_log_dir = validated;
            }
        }
        self.log_dir_warning_emitted.store(false, Ordering::Relaxed);
    }

    #[allow(dead_code)]
    pub fn with_workflow_concurrency(mut self, max_concurrent: usize) -> Self {
        self.workflow_semaphore = Arc::new(Semaphore::new(max_concurrent.max(1)));
        self
    }

    pub fn workflow_semaphore(&self) -> Arc<Semaphore> {
        Arc::clone(&self.workflow_semaphore)
    }

    pub fn with_log_filter_reloader(self, reloader: LogFilterReloader) -> Self {
        *self.log_filter_reloader.lock() = Some(reloader);
        self
    }

    pub fn logging_config(&self) -> LoggingConfig {
        self.logging_state.read().config.clone()
    }

    pub fn update_logging_config(&self, logging: LoggingConfig) {
        let new_level = logging.log_level.clone();
        let validated = crate::filemanager::validate_log_dir(self, &logging.log_dir)
            .map_err(|e| e.to_string());
        let prev_level = {
            let mut guard = self.logging_state.write();
            let prev = guard.config.log_level.clone();
            guard.config = logging;
            guard.validated_log_dir = validated;
            prev
        };
        self.log_dir_warning_emitted.store(false, Ordering::Relaxed);
        if new_level != prev_level {
            self.reload_log_level(&new_level);
        }
    }

    pub fn reload_log_level(&self, level: &str) {
        if let Some(reloader) = self.log_filter_reloader.lock().as_ref().cloned() {
            let filter = crate::logging::env_filter_from_log_level(level);
            if let Err(err) = reloader(filter) {
                tracing::warn!(
                    log_level = %level,
                    error = %err,
                    "Failed to reload tracing EnvFilter"
                );
            }
        }
    }

    #[allow(dead_code)]
    pub fn dropped_log_events(&self) -> u64 {
        self.log_writer.dropped_count()
    }

    pub fn try_mark_workflow_running(&self, wf_id: &str) -> bool {
        self.running_workflows.lock().insert(wf_id.to_string())
    }

    pub fn unmark_workflow_running(&self, wf_id: &str) {
        self.running_workflows.lock().remove(wf_id);
        self.drain_notify.notify_waiters();
    }

    pub fn begin_job(
        &self,
        kind: &str,
        target_id: &str,
        target_name: &str,
        action_label: &str,
        phase: &str,
    ) -> ActiveJobGuard {
        let id = Uuid::new_v4().to_string();
        let can_pause = matches!(kind, "tree_pull" | "sa_provision" | "workflow");
        let can_cancel = matches!(
            kind,
            "tree_pull" | "task_sync" | "drive_dedupe" | "sa_provision" | "workflow"
        );
        let job = ActiveJob {
            id: id.clone(),
            kind: kind.to_string(),
            target_id: target_id.to_string(),
            target_name: target_name.to_string(),
            action_label: action_label.to_string(),
            phase: phase.to_string(),
            processed: 0,
            total: None,
            started_at: Utc::now(),
            elapsed_seconds: 0,
            state: "running".to_string(),
            can_pause,
            can_cancel,
        };
        let control = Arc::new(JobControl::new());
        {
            let mut state = self.active_jobs.lock();
            state.jobs.push(job);
            state.controls.insert(id.clone(), control.clone());
        }
        crate::metrics::inc_active_job(kind);
        ActiveJobGuard {
            id,
            kind: kind.to_string(),
            state: self.active_jobs.clone(),
            control,
            drain_notify: self.drain_notify.clone(),
        }
    }

    pub fn get_job_control(&self, job_id: &str) -> Option<Arc<JobControl>> {
        self.active_jobs.lock().controls.get(job_id).cloned()
    }

    pub fn pause_job(&self, job_id: &str) -> Result<()> {
        let (ctrl, target_name) = {
            let mut state = self.active_jobs.lock();
            let ctrl = state
                .controls
                .get(job_id)
                .cloned()
                .ok_or_else(|| anyhow!("任务已结束或不存在"))?;
            let job = state
                .jobs
                .iter_mut()
                .find(|j| j.id == job_id)
                .ok_or_else(|| anyhow!("任务已结束或不存在"))?;
            if !job.can_pause {
                bail!("当前任务类型仅支持停止，不支持暂停");
            }
            if job.state == "cancelling" {
                bail!("任务正在停止中");
            }
            job.state = "paused".to_string();
            (ctrl, job.target_name.clone())
        };
        ctrl.pause();
        self.emit_log(
            "INFO",
            "JobControl",
            format!("任务 '{}' 已暂停，点击继续可从当前页断点续拉", target_name),
        );
        Ok(())
    }

    pub fn resume_job(&self, job_id: &str) -> Result<()> {
        let (ctrl, target_name) = {
            let mut state = self.active_jobs.lock();
            let ctrl = state
                .controls
                .get(job_id)
                .cloned()
                .ok_or_else(|| anyhow!("任务已结束或不存在"))?;
            let job = state
                .jobs
                .iter_mut()
                .find(|j| j.id == job_id)
                .ok_or_else(|| anyhow!("任务已结束或不存在"))?;
            if job.state == "cancelling" {
                bail!("任务正在停止中");
            }
            job.state = "running".to_string();
            (ctrl, job.target_name.clone())
        };
        ctrl.resume();
        self.emit_log(
            "INFO",
            "JobControl",
            format!("任务 '{}' 已恢复继续执行", target_name),
        );
        Ok(())
    }

    pub fn cancel_job(&self, job_id: &str) -> Result<()> {
        let (ctrl, target_name) = {
            let mut state = self.active_jobs.lock();
            let ctrl = state
                .controls
                .get(job_id)
                .cloned()
                .ok_or_else(|| anyhow!("任务已结束或不存在"))?;
            let job = state
                .jobs
                .iter_mut()
                .find(|j| j.id == job_id)
                .ok_or_else(|| anyhow!("任务已结束或不存在"))?;
            if !job.can_cancel {
                bail!("当前任务不支持手动停止");
            }
            job.state = "cancelling".to_string();
            job.phase = "正在安全停止...".to_string();
            (ctrl, job.target_name.clone())
        };
        ctrl.cancel();
        self.emit_log(
            "WARN",
            "JobControl",
            format!("已请求安全停止任务 '{}'，等待当前步骤结束...", target_name),
        );
        Ok(())
    }

    pub fn cancel_all_active_jobs(&self) -> usize {
        let controls: Vec<Arc<JobControl>> = {
            let mut state = self.active_jobs.lock();
            for job in state.jobs.iter_mut() {
                job.state = "cancelling".to_string();
                job.phase = "正在安全停止...".to_string();
            }
            state.controls.values().cloned().collect()
        };
        let count = controls.len();
        for ctrl in controls {
            ctrl.cancel();
        }
        count
    }

    pub fn has_active_work(&self) -> bool {
        !self.active_jobs.lock().jobs.is_empty() || !self.running_workflows.lock().is_empty()
    }

    pub async fn wait_for_drain(&self, timeout: Duration) -> bool {
        tokio::time::timeout(timeout, async {
            loop {
                if !self.has_active_work() {
                    return;
                }
                let notified = self.drain_notify.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if !self.has_active_work() {
                    return;
                }
                notified.await;
            }
        })
        .await
        .is_ok()
    }

    pub async fn shutdown_drain(&self, timeout: Duration) -> bool {
        let cancelled = self.cancel_all_active_jobs();
        if cancelled > 0 {
            tracing::info!(
                "Requested cooperative cancellation for {} active job(s) during shutdown",
                cancelled
            );
        }
        self.wait_for_drain(timeout).await
    }

    pub fn update_job_progress(
        &self,
        job_id: &str,
        phase: impl Into<String>,
        processed: usize,
        total: Option<usize>,
    ) {
        let phase_s = phase.into();
        let mut state = self.active_jobs.lock();
        if let Some(j) = state.jobs.iter_mut().find(|x| x.id == job_id) {
            if j.state != "cancelling" {
                j.phase = phase_s;
            }
            j.processed = processed;
            if total.is_some() {
                j.total = total;
            }
        }
    }

    pub fn has_active_job(&self, kind: &str, target_id: &str) -> bool {
        self.active_jobs
            .lock()
            .jobs
            .iter()
            .any(|j| j.kind == kind && j.target_id == target_id)
    }

    pub fn list_active_jobs(&self) -> Vec<ActiveJob> {
        let now = Utc::now();
        let state = self.active_jobs.lock();
        state
            .jobs
            .iter()
            .cloned()
            .map(|mut j| {
                if let Some(ctrl) = state.controls.get(&j.id) {
                    j.elapsed_seconds = ctrl.elapsed_seconds();
                } else {
                    j.elapsed_seconds = (now - j.started_at).num_seconds().max(0) as u64;
                }
                j
            })
            .collect()
    }

    pub fn emit_log(&self, level: &str, scope: &str, message: impl Into<String>) {
        let msg = message.into();
        let (logging_cfg, validated_log_dir) = {
            let guard = self.logging_state.read();
            (guard.config.clone(), guard.validated_log_dir.clone())
        };
        let level_upper = level.to_ascii_uppercase();
        if logging_cfg.log_level.eq_ignore_ascii_case("quiet")
            && level_upper != "ERROR"
            && level_upper != "WARN"
        {
            return;
        }
        let id = self.log_seq.fetch_add(1, Ordering::Relaxed);
        match level_upper.as_str() {
            "ERROR" => {
                tracing::error!(event_level = %level, scope = %scope, event_id = id, "{}", msg);
            }
            "WARN" | "WARNING" => {
                tracing::warn!(event_level = %level, scope = %scope, event_id = id, "{}", msg);
            }
            "DEBUG" => {
                tracing::debug!(event_level = %level, scope = %scope, event_id = id, "{}", msg);
            }
            _ => {
                tracing::info!(event_level = %level, scope = %scope, event_id = id, "{}", msg);
            }
        }
        let ev = RealtimeLogEvent {
            id,
            timestamp: Utc::now(),
            level: level.to_string(),
            scope: scope.to_string(),
            message: msg.clone(),
        };
        {
            let mut ring = self.log_ring.lock();
            if ring.len() >= 500 {
                ring.pop_front();
            }
            ring.push_back(ev.clone());
        }
        let _ = self.log_tx.send(ev.clone());

        if logging_cfg.log_save_enabled {
            match validated_log_dir {
                Ok(validated_dir) => {
                    let entry = LogWriteEntry {
                        log_dir: validated_dir,
                        date: ev.timestamp.format("%Y-%m-%d").to_string(),
                        line: format!(
                            "{} [{}][{}] {}",
                            ev.timestamp.to_rfc3339(),
                            level,
                            scope,
                            msg
                        ),
                        max_size_bytes: logging_cfg.log_max_size_mb.saturating_mul(1024 * 1024),
                    };
                    self.log_writer.try_write(entry);
                }
                Err(err) => {
                    if !self.log_dir_warning_emitted.swap(true, Ordering::Relaxed) {
                        tracing::warn!(
                            log_dir = %logging_cfg.log_dir,
                            error = %err,
                            "Skipping disk log write because logging.log_dir failed confinement validation"
                        );
                    }
                }
            }
        }
    }

    #[allow(dead_code)]
    pub async fn flush_and_close_log_writer(&self) {
        self.log_writer.flush_and_close().await;
    }

    pub async fn clear_file_logs(&self, log_dir: PathBuf) -> usize {
        let raw = log_dir.to_string_lossy();
        match crate::filemanager::validate_log_dir(self, &raw) {
            Ok(validated_dir) => self.log_writer.clear_files(validated_dir).await,
            Err(err) => {
                tracing::warn!(
                    log_dir = %raw,
                    error = %err,
                    "Skipping clear_file_logs because logging.log_dir failed confinement validation"
                );
                0
            }
        }
    }

    pub async fn cleanup_expired_logs(&self, log_dir: PathBuf, retention_days: u64) -> usize {
        let raw = log_dir.to_string_lossy();
        match crate::filemanager::validate_log_dir(self, &raw) {
            Ok(validated_dir) => {
                self.log_writer
                    .cleanup_expired(validated_dir, retention_days)
                    .await
            }
            Err(err) => {
                tracing::warn!(
                    log_dir = %raw,
                    error = %err,
                    "Skipping cleanup_expired_logs because logging.log_dir failed confinement validation"
                );
                0
            }
        }
    }

    pub async fn shutdown_log_writer(&self) {
        self.log_writer.shutdown().await;
    }

    pub fn get_buffered_logs(&self) -> Vec<RealtimeLogEvent> {
        self.log_ring.lock().iter().cloned().collect()
    }

    pub fn clear_buffered_logs(&self) {
        self.log_ring.lock().clear();
    }

    /// Per-drive SQLite state lock (innermost lock).
    /// Lock ordering invariant (strict 4-lock hierarchy):
    ///   1. `drive_maintenance_locks` OR `drive_incremental_locks` (never nested with each other)
    ///   2. `strm_dir_locks` (multiple dirs always acquired in sorted lexicographical order)
    ///   3. `drive_locks` (ALWAYS innermost — never acquire any other lock while holding `drive_locks`)
    fn lock_for_drive(&self, drive_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.drive_locks.lock();
        map.entry(drive_id.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    fn normalize_strm_dir_key(dir: &Path) -> String {
        let raw_trimmed = dir.to_string_lossy().trim().to_string();
        if raw_trimmed.is_empty() {
            return String::new();
        }
        let mut s = raw_trimmed.replace('\\', "/");

        // Strip Windows verbatim prefixes (`\\?\UNC\` / `//?/UNC/` -> `//`, `\\?\` / `//?/` -> stripped).
        if s.len() >= 8 && s[..8].eq_ignore_ascii_case("//?/unc/") {
            s = format!("//{}", &s[8..]);
        } else if let Some(rest) = s.strip_prefix("//?/") {
            s = rest.to_string();
        }

        // Detect root prefix (UNC `//`, Windows drive `C:`/`C:/`, or POSIX `/`).
        let is_unc = s.starts_with("//");
        let (drive_prefix, has_drive_root_slash, rest): (Option<String>, bool, &str) = if is_unc {
            (None, false, &s[2..])
        } else {
            let bytes = s.as_bytes();
            if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
                let dp = s[..2].to_string();
                let after = &s[2..];
                if let Some(after_slash) = after.strip_prefix('/') {
                    (Some(dp), true, after_slash)
                } else {
                    (Some(dp), false, after)
                }
            } else {
                (None, false, s.as_str())
            }
        };
        let is_posix_abs = !is_unc && drive_prefix.is_none() && rest.starts_with('/');
        let is_rooted = is_unc || is_posix_abs || (drive_prefix.is_some() && has_drive_root_slash);

        // Lexical normalization: collapse duplicate `/`, drop `.`, resolve `..`.
        let mut comps: Vec<&str> = Vec::new();
        for seg in rest.split('/') {
            if seg.is_empty() || seg == "." {
                continue;
            }
            if seg == ".." {
                if let Some(&last) = comps.last() {
                    if last != ".." {
                        comps.pop();
                        continue;
                    }
                }
                if !is_rooted {
                    comps.push("..");
                }
            } else {
                comps.push(seg);
            }
        }

        #[allow(unused_mut)]
        let mut normalized = if is_unc {
            format!("//{}", comps.join("/"))
        } else if let Some(dp) = drive_prefix {
            if has_drive_root_slash {
                if comps.is_empty() {
                    format!("{}/", dp)
                } else {
                    format!("{}/{}", dp, comps.join("/"))
                }
            } else if comps.is_empty() {
                dp
            } else {
                format!("{}{}", dp, comps.join("/"))
            }
        } else if is_posix_abs {
            if comps.is_empty() {
                "/".to_string()
            } else {
                format!("/{}", comps.join("/"))
            }
        } else if comps.is_empty() {
            ".".to_string()
        } else {
            comps.join("/")
        };

        #[cfg(windows)]
        {
            normalized = normalized.to_lowercase();
        }
        normalized
    }

    /// Collects all effective local STRM root directories for a task, including `task.strm_output_dir`
    /// and every `folder_mappings[*].strm_sub_dir` resolved via `resolve_mapping_strm_root`
    /// (covering absolute `strm_sub_dir` overrides).
    fn collect_task_strm_roots(task: &SyncTask) -> Vec<PathBuf> {
        let base_strm_root = PathBuf::from(&task.strm_output_dir);
        let mut roots = Vec::new();
        if !task.strm_output_dir.trim().is_empty() {
            roots.push(base_strm_root.clone());
        }
        for m in task.effective_mappings() {
            let m_root = Self::resolve_mapping_strm_root(&base_strm_root, &m.strm_sub_dir);
            if !m_root.as_os_str().is_empty() {
                roots.push(m_root);
            }
        }
        roots
    }

    /// Acquires `strm_dir_locks` for a single output directory (serializing overlapping parent/child
    /// subtrees) with cooperative `JobControl` cancellation.
    /// Lock ordering invariant: ALWAYS acquire `strm_dir_locks` BEFORE `drive_locks`, and AFTER
    /// `drive_maintenance_locks` / `drive_incremental_locks`.
    #[cfg(test)]
    async fn lock_for_strm_dir_cancellable(
        &self,
        dir: &Path,
        ctrl: Option<&JobControl>,
    ) -> Result<StrmDirLockGuard> {
        self.strm_dir_locks
            .lock_dirs_cancellable(&[dir.to_path_buf()], ctrl)
            .await
    }

    #[cfg(test)]
    fn try_lock_strm_dir(&self, dir: &Path) -> Option<StrmDirLockGuard> {
        self.strm_dir_locks.try_lock_dirs(&[dir.to_path_buf()])
    }

    /// Atomically acquires `strm_dir_locks` for a set of output directories (deduplicated,
    /// parent-collapsed, and overlap-checked against active parent/child locks) with cooperative
    /// `JobControl` cancellation.
    async fn lock_for_strm_dirs_cancellable(
        &self,
        dirs: &[PathBuf],
        ctrl: Option<&JobControl>,
    ) -> Result<StrmDirLockGuard> {
        self.strm_dir_locks.lock_dirs_cancellable(dirs, ctrl).await
    }

    fn build_incremental_apply_snapshot(
        db: &BlockingReadDb,
        drive_id: &str,
        changes: &[ResolvedCloudChange],
        overlay: &StagedTreeOverlay,
    ) -> IncrementalApplySnapshot {
        let mut snapshot = IncrementalApplySnapshot::default();
        for ch in changes {
            if ch.is_dir && ch.new_path.is_some() && !snapshot.dir_subtrees.contains_key(&ch.file_id)
            {
                if let Ok(descendants) =
                    overlay.list_subtree_files_with_rel_path(db, drive_id, &ch.file_id)
                {
                    snapshot.dir_subtrees.insert(ch.file_id.clone(), descendants);
                }
            }
            if !ch.old_parent_id.is_empty()
                && !ch.old_name.is_empty()
                && (ch.new_path.is_none() || ch.old_path != ch.new_path)
            {
                let key = (
                    ch.old_parent_id.clone(),
                    ch.old_name.clone(),
                    ch.file_id.clone(),
                );
                snapshot.surviving_siblings.entry(key).or_insert_with(|| {
                    overlay
                        .find_surviving_sibling(
                            db,
                            drive_id,
                            &ch.old_parent_id,
                            &ch.old_name,
                            &ch.file_id,
                        )
                        .unwrap_or(false)
                });
            }
        }
        snapshot
    }

    /// Per-drive maintenance lock serializing heavy full-tree pulls and cloud dedupe runs
    /// without blocking `drive_locks` for real-time webhooks or incremental syncs.
    /// Lock ordering invariant: ALWAYS acquire `drive_maintenance_locks` BEFORE `drive_locks`,
    /// and NEVER nest `drive_maintenance_locks` with `drive_incremental_locks`.
    pub(crate) fn maintenance_lock_for_drive(&self, drive_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.drive_maintenance_locks.lock();
        map.entry(drive_id.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    /// Per-drive incremental lock serializing overlapping incremental sync runs (e.g. bursty
    /// Google Push webhooks during an unlocked Rclone barrier wait) so they do not duplicate
    /// the same `[T0 -> T1]` fetch/notify cycle, while keeping `drive_locks` free for other
    /// drive operations.
    /// Lock ordering invariant: ALWAYS acquire `drive_incremental_locks` BEFORE `drive_locks`,
    /// and NEVER nest `drive_incremental_locks` with `drive_maintenance_locks`.
    fn incremental_lock_for_drive(&self, drive_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.drive_incremental_locks.lock();
        map.entry(drive_id.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    /// Dispatches collected downstream Emby, webhook, and broadcast notifications.
    /// Caller MUST NOT hold `drive_locks`.
    async fn dispatch_pending_downstream(&self, items: Vec<PendingTaskDownstream>) {
        for item in items {
            for alert in item.extra_broadcasts {
                let _ = self
                    .dispatcher
                    .broadcast_notification(
                        &item.cfg,
                        &self.gdrive.get_client(),
                        &alert.event_kind,
                        &alert.title,
                        &alert.body,
                    )
                    .await;
            }
            if !item.downstream_events.is_empty() {
                let summary = IntegrationDispatcher::format_tree_summary(
                    &item.summary_title,
                    &item.stats,
                    &item.downstream_events,
                );
                let proxy_client = self.gdrive.get_client();
                let (emby_logs, webhook_logs, _notify_logs) = tokio::join!(
                    self.dispatcher.notify_emby_changes(
                        &item.cfg.emby_servers,
                        &item.downstream_events,
                        &item.protected_roots,
                    ),
                    self.dispatcher.notify_outbound_webhooks(
                        &item.cfg.outbound_webhooks,
                        &item.task_name,
                        &item.drive_id,
                        &item.downstream_events,
                        &item.protected_roots,
                    ),
                    self.dispatcher.broadcast_notification(
                        &item.cfg,
                        &proxy_client,
                        &item.broadcast_event,
                        &item.broadcast_title,
                        &summary,
                    ),
                );
                for m in emby_logs {
                    self.emit_log("INFO", "Emby", m);
                }
                for m in webhook_logs {
                    self.emit_log("INFO", "Webhook", m);
                }
            }
        }
    }

    async fn ensure_task_mount_healthy(&self, task: &SyncTask, cfg: &AppConfig) -> Result<()> {
        if task.mount_check_group_id.trim().is_empty() {
            return Ok(());
        }
        if let Some(rule) = cfg
            .mount_checks
            .iter()
            .find(|r| r.id == task.mount_check_group_id && r.enabled)
        {
            if let Err(e) = self.dispatcher.check_mount_rule(rule).await {
                let alert = format!(
                    "任务 '{}' 关联的掉盘检测 '{}' 未通过，已中止执行：{}",
                    task.name, rule.name, e
                );
                self.emit_log("ERROR", "MountGuard", &alert);
                let _ = self
                    .dispatcher
                    .broadcast_notification(
                        cfg,
                        &self.gdrive.get_client(),
                        "circuit_breaker",
                        "StrmFlow 掉盘拦截告警",
                        &alert,
                    )
                    .await;
                bail!(alert);
            }
        }
        Ok(())
    }

    pub fn resolve_mapping_strm_root(base_strm_dir: &Path, strm_sub_dir: &str) -> PathBuf {
        let sub = strm_sub_dir.trim();
        if sub.is_empty() {
            return base_strm_dir.to_path_buf();
        }
        let sub_path = Path::new(sub);
        if sub_path.is_absolute() || sub.contains(':') {
            return sub_path.to_path_buf();
        }
        Self::join_rel(base_strm_dir, sub).unwrap_or_else(|e| {
            tracing::warn!(
                sub = %sub,
                error = %e,
                "Unsafe strm_sub_dir rejected; falling back to base_strm_dir"
            );
            base_strm_dir.to_path_buf()
        })
    }

    pub fn resolve_mapping_mount_root(
        task: &SyncTask,
        drive_name: &str,
        mapping: &TaskFolderMapping,
    ) -> String {
        if !mapping.local_mount_path.trim().is_empty() {
            return mapping.local_mount_path.trim().to_string();
        }
        if task.folder_mappings.is_empty() || task.local_mount_root.trim().is_empty() {
            return task.local_mount_root.trim().to_string();
        }
        let prefix = Self::normalize_monitor_prefix(drive_name, &mapping.cloud_path);
        let drive_root = format!("/{}", drive_name);
        let rel_under_drive = if prefix == drive_root {
            ""
        } else if let Some(rest) = prefix.strip_prefix(&format!("{}/", drive_root)) {
            rest
        } else {
            prefix.trim_matches('/')
        };
        if rel_under_drive.is_empty() {
            task.local_mount_root.trim().to_string()
        } else {
            let base = task.local_mount_root.trim().trim_end_matches(['/', '\\']);
            if base.contains('\\') {
                format!("{}\\{}", base, rel_under_drive.replace('/', "\\"))
            } else {
                format!("{}/{}", base, rel_under_drive)
            }
        }
    }

    /// Synchronously registers the `tree_pull` ActiveJob before spawning so `/api/jobs/active`
    /// already contains the job before HTTP 200 returns. Returns `Ok(false)` if already pulling.
    pub async fn spawn_pull_drive_full_tree(&self, drive_id: &str) -> Result<bool> {
        self.spawn_pull_drive_full_tree_ex(drive_id, false).await
    }

    pub async fn spawn_pull_drive_full_tree_ex(
        &self,
        drive_id: &str,
        continue_calibrate: bool,
    ) -> Result<bool> {
        if self.has_active_job("tree_pull", drive_id) {
            return Ok(false);
        }
        let drive = self
            .db
            .get_drive(drive_id)
            .await?
            .ok_or_else(|| anyhow!("Drive '{}' not found", drive_id))?;
        let job_guard = self.begin_job(
            "tree_pull",
            &drive.drive_id,
            &drive.drive_name,
            if continue_calibrate {
                "全量拉取目录树（续探）"
            } else {
                "全量拉取目录树"
            },
            "正在准备从 Google Drive 拉取节点列表...",
        );
        let coord = self.clone();
        let did = drive.drive_id.clone();
        tokio::spawn(async move {
            let _guard = job_guard;
            let jid = _guard.id().to_string();
            if let Err(e) = coord
                .pull_drive_full_tree_with_job(&did, Some(&jid), continue_calibrate, None)
                .await
            {
                coord.emit_log("ERROR", "TreeSync", format!("拉取目录树失败 ({}): {}", did, e));
            }
        });
        Ok(true)
    }

    #[allow(dead_code)]
    pub async fn pull_drive_full_tree(&self, drive_id: &str) -> Result<DriveRecord> {
        self.pull_drive_full_tree_with_control(drive_id, None).await
    }

    pub async fn pull_drive_full_tree_with_control(
        &self,
        drive_id: &str,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<DriveRecord> {
        self.pull_drive_full_tree_with_job(drive_id, None, false, parent_ctrl)
            .await
    }

    async fn pull_drive_full_tree_with_job(
        &self,
        drive_id: &str,
        existing_job_id: Option<&str>,
        continue_calibrate: bool,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<DriveRecord> {
        let maint_lock = self.maintenance_lock_for_drive(drive_id);
        let _maint_guard = lock_mutex_cancellable(&maint_lock, parent_ctrl).await?;

        let drive = self
            .db
            .get_drive(drive_id)
            .await?
            .ok_or_else(|| anyhow!("Drive '{}' not found", drive_id))?;
        let had_prior_token = !drive.start_page_token.trim().is_empty();

        let Some(outcome) = self
            .pull_drive_full_tree_two_phase_with_control(
                drive_id,
                existing_job_id,
                continue_calibrate,
                had_prior_token,
                true,
                parent_ctrl,
            )
            .await?
        else {
            return Ok(drive);
        };
        if parent_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
            bail!("任务已取消");
        }

        let mut pending_downstream: Vec<PendingTaskDownstream> = Vec::new();
        let mut reconcile_all_ok = true;
        if had_prior_token && (outcome.window_change_count > 0 || outcome.needs_reconcile) {
            let cfg = self.db.load_config()?;
            let tasks: Vec<SyncTask> = self
                .db
                .list_tasks()
                .await?
                .into_iter()
                .filter(|t| t.enabled && t.drive_id == drive_id)
                .collect();
            let affected_tasks = Self::select_affected_tasks_for_window_changes(
                &tasks,
                &outcome.drive.drive_name,
                &outcome.changed_paths,
                outcome.has_unresolved_delete,
            );

            if !affected_tasks.is_empty() {
                // Run Rclone barrier OUTSIDE `drive_locks` while still completing before local mount reads.
                let need_sync_rclone = should_use_sync_rclone_barrier(&affected_tasks, &cfg);
                if !outcome.rclone_hints.is_empty() {
                    let rc_logs = self
                        .dispatcher
                        .notify_rclone(
                            &cfg.rclone_shared_mappings,
                            &cfg.rclone_targets,
                            &outcome.rclone_hints,
                            need_sync_rclone,
                        )
                        .await;
                    let did_rclone = !rc_logs.is_empty();
                    for msg in rc_logs {
                        self.emit_log("INFO", "Rclone", msg);
                    }
                    if did_rclone && need_sync_rclone && cfg.server.rclone_wait_seconds > 0 {
                        tokio::time::sleep(Duration::from_secs(
                            cfg.server.rclone_wait_seconds.min(120),
                        ))
                        .await;
                    }
                }

                self.emit_log(
                    "INFO",
                    "TreeSync",
                    format!(
                        "网盘 '{}' 建树窗口期捕获 {} 条并发变更，正在对 {} 个受影响任务执行本地差量对账...",
                        outcome.drive.drive_name,
                        outcome.window_change_count,
                        affected_tasks.len()
                    ),
                );

                // Pre-check mount health outside `drive_locks` so mount-guard alerts never hold `drive_locks`.
                let mut healthy_tasks = Vec::with_capacity(affected_tasks.len());
                for t in affected_tasks {
                    if let Err(e) = self.ensure_task_mount_healthy(&t, &cfg).await {
                        reconcile_all_ok = false;
                        self.emit_log(
                            "ERROR",
                            "TreeRebuildReconcile",
                            format!("任务 '{}' 建树并发对账失败: {}", t.name, e),
                        );
                    } else {
                        healthy_tasks.push(t);
                    }
                }

                // Run deferred window commit and task reconciliation with narrow `drive_locks` sections.
                if !reconcile_all_ok {
                    if !outcome.deferred_window_changes.is_empty()
                        || outcome.pending_window_token.is_some()
                    {
                        self.emit_log(
                            "WARN",
                            "TreeRebuildReconcile",
                            format!(
                                "网盘 '{}' 建树窗口期部分任务挂载校验失败，暂缓应用窗口变更与推进游标，待下轮增量自动补齐",
                                outcome.drive.drive_name
                            ),
                        );
                    }
                    if !healthy_tasks.is_empty() {
                        let (_, mut pd_items) = self
                            .reconcile_tree_rebuild_window_with_control(
                                drive_id,
                                &outcome.drive.drive_name,
                                &outcome.token_before,
                                Vec::new(),
                                None,
                                healthy_tasks,
                                &cfg,
                                false,
                                parent_ctrl,
                            )
                            .await?;
                        pending_downstream.append(&mut pd_items);
                    }
                } else {
                    let (_, mut pd_items) = self
                        .reconcile_tree_rebuild_window_with_control(
                            drive_id,
                            &outcome.drive.drive_name,
                            &outcome.token_before,
                            outcome.deferred_window_changes,
                            outcome.pending_window_token.as_deref(),
                            healthy_tasks,
                            &cfg,
                            true,
                            parent_ctrl,
                        )
                        .await?;
                    pending_downstream.append(&mut pd_items);
                }
            } else if !outcome.deferred_window_changes.is_empty()
                || outcome.pending_window_token.is_some()
            {
                let lock = self.lock_for_drive(drive_id);
                let _guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                let _ = self
                    .commit_deferred_window_changes_cas_locked(
                        drive_id,
                        &outcome.drive.drive_name,
                        &outcome.token_before,
                        outcome.deferred_window_changes,
                        outcome.pending_window_token.as_deref(),
                    )
                    .await?;
            }
        } else if !outcome.deferred_window_changes.is_empty()
            || outcome.pending_window_token.is_some()
        {
            let lock = self.lock_for_drive(drive_id);
            let _guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
            let _ = self
                .commit_deferred_window_changes_cas_locked(
                    drive_id,
                    &outcome.drive.drive_name,
                    &outcome.token_before,
                    outcome.deferred_window_changes,
                    outcome.pending_window_token.as_deref(),
                )
                .await?;
        }

        drop(_maint_guard);

        // Dispatch downstream Emby, webhook, and broadcast notifications OUTSIDE `drive_locks`.
        if !pending_downstream.is_empty() {
            self.dispatch_pending_downstream(pending_downstream).await;
        }

        Ok(self.db.get_drive(drive_id).await?.unwrap_or(outcome.drive))
    }

    async fn fetch_drive_tree_pages_controlled(
        &self,
        drive: &DriveRecord,
        acc: &GoogleAccount,
        existing_job_id: Option<&str>,
        continue_calibrate: bool,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<Option<(String, Vec<CloudNode>, String, Option<ActiveJobGuard>)>> {
        let owned_job_guard = if existing_job_id.is_none() {
            let g = self.begin_job(
                "tree_pull",
                &drive.drive_id,
                &drive.drive_name,
                "全量拉取目录树",
                "正在从 Google Drive 拉取节点列表...",
            );
            if let Some(p) = parent_ctrl {
                p.link_child(&g.control());
            }
            Some(g)
        } else {
            None
        };
        let job_id = existing_job_id
            .map(|s| s.to_string())
            .or_else(|| owned_job_guard.as_ref().map(|g| g.id().to_string()))
            .unwrap_or_default();
        let ctrl = self
            .get_job_control(&job_id)
            .unwrap_or_else(|| Arc::new(JobControl::new()));
        if let Some(p) = parent_ctrl {
            p.link_child(&ctrl);
        }

        let prev_total = if drive.total_nodes > 0 {
            Some(drive.total_nodes as usize)
        } else {
            None
        };
        self.update_job_progress(
            &job_id,
            "正在从 Google Drive 拉取节点列表...",
            0,
            prev_total,
        );

        let (pool_accounts, pool_key, pool_strategy, _legacy_conc, cooldown_base) =
            self.resolve_drive_read_pool(drive, acc).await;
        let carrier_accounts = pool_accounts.iter().filter(|a| a.enabled).count().max(1);
        let carrier_projects = crate::gdrive::count_distinct_projects(&pool_accounts);
        let rec_cap =
            crate::gdrive::recommended_tree_stream_cap(carrier_accounts, carrier_projects);
        let hard_cap = crate::gdrive::hard_tree_stream_cap(carrier_accounts);
        let eff_cap = if drive.pull_stream_cap > 0 {
            drive.pull_stream_cap.clamp(1, hard_cap)
        } else {
            rec_cap
        };
        let is_manual = drive.pull_concurrency_mode == "manual";
        let is_continue_round = continue_calibrate && !is_manual && drive.pull_concurrency > 0;
        let pull_plan = if !drive.is_team_drive || drive.drive_id == "root" {
            crate::gdrive::PooledPullPlan {
                fixed_workers: 1,
                max_streams: 1,
                calibrate: false,
            }
        } else if is_manual {
            crate::gdrive::PooledPullPlan {
                fixed_workers: drive.pull_concurrency.clamp(1, eff_cap),
                max_streams: eff_cap,
                calibrate: false,
            }
        } else if is_continue_round {
            crate::gdrive::PooledPullPlan {
                fixed_workers: drive.pull_concurrency.clamp(1, eff_cap),
                max_streams: eff_cap,
                calibrate: true,
            }
        } else if drive.pull_concurrency > 0 {
            crate::gdrive::PooledPullPlan {
                fixed_workers: drive.pull_concurrency.clamp(1, eff_cap),
                max_streams: eff_cap,
                calibrate: false,
            }
        } else {
            let start_streams = if carrier_accounts <= 1 {
                2
            } else {
                (carrier_accounts / 2).clamp(4, 16)
            }
            .min(eff_cap)
            .max(1);
            crate::gdrive::PooledPullPlan {
                fixed_workers: start_streams,
                max_streams: eff_cap,
                calibrate: true,
            }
        };

        self.emit_log(
            "INFO",
            "TreeSync",
            if pull_plan.calibrate {
                format!(
                    "开始拉取网盘 '{}' ({}) 全量目录树（{}：从 {} 流起步，上限 {} 流 · 载体 {} 号 / {} 项目）...",
                    drive.drive_name,
                    drive.drive_id,
                    if is_continue_round {
                        "分轮续探校对"
                    } else {
                        "自动快速探顶校对"
                    },
                    pull_plan.fixed_workers,
                    pull_plan.max_streams,
                    carrier_accounts,
                    carrier_projects
                )
            } else if pull_plan.fixed_workers > 1 {
                format!(
                    "开始拉取网盘 '{}' ({}) 全量目录树（{} {} 流，上限 {} 流 · 载体 {} 号 / {} 项目）...",
                    drive.drive_name,
                    drive.drive_id,
                    if is_manual { "手动指定" } else { "已锁定" },
                    pull_plan.fixed_workers,
                    pull_plan.max_streams,
                    carrier_accounts,
                    carrier_projects
                )
            } else {
                format!(
                    "开始拉取网盘 '{}' ({}) 全量目录树（单流）...",
                    drive.drive_name, drive.drive_id
                )
            },
        );
        let hub = self.clone();
        let dname = drive.drive_name.clone();
        let jid_cb = job_id.clone();
        let hub_log = self.clone();
        let dname_log = drive.drive_name.clone();

        let pulled = self
            .gdrive
            .pull_full_drive_tree_pooled(
                acc,
                &pool_accounts,
                &pool_key,
                pool_strategy,
                pull_plan,
                cooldown_base,
                &drive.drive_id,
                drive.is_team_drive,
                Some(ctrl),
                move |page, cnt, cur_workers, is_calibrating| {
                    let phase_msg = if is_calibrating && cur_workers > 1 {
                        format!(
                            "已拉取 {} 页（累计 {} 条节点 · 探顶中 {} 流）",
                            page, cnt, cur_workers
                        )
                    } else if cur_workers > 1 {
                        format!(
                            "已拉取 {} 页（累计 {} 条节点 · {} 流并发）",
                            page, cnt, cur_workers
                        )
                    } else {
                        format!("已拉取 {} 页（累计 {} 条节点）", page, cnt)
                    };
                    hub.update_job_progress(&jid_cb, phase_msg, cnt, prev_total);
                    if page == 1 || page % 25 == 0 {
                        hub.emit_log(
                            "INFO",
                            "TreeSync",
                            format!("[{}] 已拉取 {} 页（累计 {} 条节点）", dname, page, cnt),
                        );
                    }
                },
                move |msg| {
                    hub_log.emit_log("INFO", "TreeSync", format!("[{}] {}", dname_log, msg));
                },
            )
            .await?;

        match pulled {
            Some(res) => {
                if let Some(cal_w) = res.calibrated_workers {
                    if let Err(e) = self
                        .db
                        .save_drive_calibrated_concurrency(
                            &drive.drive_id,
                            cal_w,
                            res.calibration_finalized,
                        )
                        .await
                    {
                        self.emit_log(
                            "WARN",
                            "TreeSync",
                            format!("保存网盘 '{}' 探顶流数失败: {}", drive.drive_name, e),
                        );
                    } else if res.calibration_finalized {
                        self.emit_log(
                            "SUCCESS",
                            "TreeSync",
                            format!(
                                "[{}] 探顶校对完成：已最终锁定最优流数 {} 流（后续拉树直接满速起跑，可随时手动修改或重新校对）",
                                drive.drive_name, cal_w
                            ),
                        );
                    } else {
                        self.emit_log(
                            "SUCCESS",
                            "TreeSync",
                            format!(
                                "[{}] 本轮探顶到达 {} 流时整盘已拉完（尚未触顶，上限 {} 流）：已先按 {} 流保底生效；若对当前耗时满意可直接沿用，想继续提速可点击「继续探顶」从 {} 流起步",
                                drive.drive_name, cal_w, eff_cap, cal_w, cal_w
                            ),
                        );
                    }
                }
                Ok(Some((res.start_token, res.nodes, job_id, owned_job_guard)))
            }
            None => {
                self.emit_log(
                    "WARN",
                    "TreeSync",
                    format!(
                        "网盘 '{}' 全量拉取已手动停止，原有目录树与游标保持不变",
                        drive.drive_name
                    ),
                );
                Ok(None)
            }
        }
    }

    /// Resolves the active read account pool for a drive (falls back to `[primary_acc]`).
    pub async fn resolve_drive_read_pool(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
    ) -> (Vec<GoogleAccount>, String, PoolScheduleStrategy, usize, u64) {
        let pool_id = drive.pool_id.trim().to_string();
        if !pool_id.is_empty() {
            if let Ok(Some(resolved)) = self
                .db
                .run_blocking(move |db| {
                    let Some(pool) = db.get_pool(&pool_id)? else {
                        return Ok(None);
                    };
                    let mut accts_map = db
                        .get_accounts_by_ids(&pool.account_ids)
                        .unwrap_or_default();
                    let mut accts = Vec::with_capacity(accts_map.len());
                    let mut seen = HashSet::with_capacity(pool.account_ids.len());
                    for aid in &pool.account_ids {
                        if seen.insert(aid.as_str()) {
                            if let Some(a) = accts_map.remove(aid) {
                                if a.enabled {
                                    accts.push(a);
                                }
                            }
                        }
                    }
                    if accts.is_empty() {
                        Ok(None)
                    } else {
                        Ok(Some((
                            accts,
                            pool.id,
                            pool.strategy,
                            pool.max_concurrency.clamp(1, 16),
                            pool.cooldown_base_secs.max(5),
                        )))
                    }
                })
                .await
            {
                return resolved;
            }
        }
        (
            vec![primary_acc.clone()],
            format!("drive:{}", drive.drive_id),
            PoolScheduleStrategy::Failover,
            1,
            15,
        )
    }

    async fn resolve_drive_read_pool_cached(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
    ) -> ResolvedReadPool {
        let (accts, pool_key, strategy, _max_concurrency, cooldown_base_secs) =
            self.resolve_drive_read_pool(drive, primary_acc).await;
        ResolvedReadPool {
            accounts: Arc::new(accts),
            pool_key,
            strategy,
            cooldown_base_secs,
        }
    }

    /// Checks whether `acc` is eligible for write operations on `drive_id`,
    /// combining `enabled`, `!read_only_lock`, and any cached Google Drive role probe.
    pub fn is_account_writable_for_drive(
        acc: &GoogleAccount,
        cached_role: Option<&AccountDriveRole>,
        require_trash_move: bool,
    ) -> bool {
        if !acc.enabled || acc.read_only_lock {
            return false;
        }
        if let Some(r) = cached_role {
            // Do not permanently block on transient probe network errors; block only definitive insufficient roles.
            if r.role != "error" {
                return if require_trash_move {
                    r.can_trash_move
                } else {
                    r.can_upload
                };
            }
        }
        true
    }

    /// Resolves writable accounts for a drive (for metadata upload or cloud dedupe).
    /// - If `explicit_pool_id` is non-empty, ONLY writable accounts in that pool are returned (no silent fallback).
    /// - Otherwise tries writable accounts in `drive.pool_id`, and falls back to `primary_acc` if writable.
    pub async fn resolve_drive_write_pool(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
        explicit_pool_id: Option<&str>,
        require_trash_move: bool,
    ) -> (Vec<GoogleAccount>, String, PoolScheduleStrategy, u64) {
        let drive_id = drive.drive_id.clone();
        let drive_pool_id = drive.pool_id.trim().to_string();
        let primary_acc_owned = primary_acc.clone();
        let explicit_pid = explicit_pool_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        self.db
            .run_blocking(move |db| {
                let role_map = db
                    .list_account_drive_roles_for_drive(&drive_id)
                    .unwrap_or_default();

                let collect_pool =
                    |pid: &str| -> Option<(Vec<GoogleAccount>, String, PoolScheduleStrategy, u64)> {
                        let pool = db.get_pool(pid).ok()??;
                        let mut accts_map = db
                            .get_accounts_by_ids(&pool.account_ids)
                            .unwrap_or_default();
                        let mut accts = Vec::with_capacity(accts_map.len());
                        let mut seen = HashSet::with_capacity(pool.account_ids.len());
                        for aid in &pool.account_ids {
                            if seen.insert(aid.as_str()) {
                                if let Some(a) = accts_map.remove(aid) {
                                    if Self::is_account_writable_for_drive(
                                        &a,
                                        role_map.get(&a.id),
                                        require_trash_move,
                                    ) {
                                        accts.push(a);
                                    }
                                }
                            }
                        }
                        Some((
                            accts,
                            format!("write:{}", pool.id),
                            pool.strategy,
                            pool.cooldown_base_secs.max(5),
                        ))
                    };

                if let Some(pid) = explicit_pid.as_deref() {
                    if let Some(res) = collect_pool(pid) {
                        return Ok(res);
                    }
                    return Ok((
                        Vec::new(),
                        format!("write:{}", pid),
                        PoolScheduleStrategy::LeastInflight,
                        15,
                    ));
                }

                if !drive_pool_id.is_empty() {
                    if let Some((accts, key, strat, cd)) = collect_pool(&drive_pool_id) {
                        if !accts.is_empty() {
                            return Ok((accts, key, strat, cd));
                        }
                    }
                }

                if Self::is_account_writable_for_drive(
                    &primary_acc_owned,
                    role_map.get(&primary_acc_owned.id),
                    require_trash_move,
                ) {
                    Ok((
                        vec![primary_acc_owned],
                        format!("write:drive:{}", drive_id),
                        PoolScheduleStrategy::Failover,
                        15,
                    ))
                } else {
                    Ok((
                        Vec::new(),
                        format!("write:drive:{}", drive_id),
                        PoolScheduleStrategy::Failover,
                        15,
                    ))
                }
            })
            .await
            .unwrap_or_else(|_| {
                (
                    Vec::new(),
                    format!("write:drive:{}", drive.drive_id),
                    PoolScheduleStrategy::Failover,
                    15,
                )
            })
    }

    pub async fn download_cloud_file_bytes(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
        file_id: &str,
    ) -> Result<Vec<u8>> {
        let (accts, pkey, strat, _conc, cooldown) =
            self.resolve_drive_read_pool(drive, primary_acc).await;
        self.gdrive
            .download_file_bytes_pooled(&accts, &pkey, strat, cooldown, &drive.drive_id, file_id)
            .await
    }

    pub async fn download_cloud_file_to_path(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
        file_id: &str,
        target: &Path,
    ) -> Result<u64> {
        let (accts, pkey, strat, _conc, cooldown) =
            self.resolve_drive_read_pool(drive, primary_acc).await;
        self.gdrive
            .download_file_to_path_pooled(
                &accts,
                &pkey,
                strat,
                cooldown,
                &drive.drive_id,
                file_id,
                target,
            )
            .await
    }

    pub async fn download_cloud_file_stream(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
        file_id: &str,
    ) -> Result<reqwest::Response> {
        let (accts, pkey, strat, _conc, cooldown) =
            self.resolve_drive_read_pool(drive, primary_acc).await;
        self.gdrive
            .download_file_stream_pooled(&accts, &pkey, strat, cooldown, &drive.drive_id, file_id)
            .await
    }

    pub async fn list_live_folder_children_for_drive(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
        folder_id: &str,
    ) -> Result<Vec<CloudNode>> {
        let (accts, pkey, strat, _conc, cooldown) =
            self.resolve_drive_read_pool(drive, primary_acc).await;
        self.gdrive
            .list_live_folder_children_pooled(
                &accts,
                &pkey,
                strat,
                cooldown,
                &drive.drive_id,
                drive.is_team_drive,
                folder_id,
            )
            .await
    }

    /// Two-phase lockless full-tree pull.
    /// Caller MUST NOT hold `self.lock_for_drive(drive_id)`.
    /// Phase 1a fetches Google Drive listing pages without holding `drive_locks`;
    /// Phase 1b fetches `[token_before -> T_win]` window changes without holding `drive_locks`
    /// BEFORE mutating SQLite (so concurrent incremental syncs never observe a half-replaced tree);
    /// Phase 2 acquires `drive_locks` ONCE (zero network I/O) to atomically commit `replace_drive_tree`
    /// and stage/commit window changes without ever regressing `start_page_token` backwards.
    /// When `maintenance_lock_held` is false, acquires `maintenance_lock_for_drive(drive_id)`
    /// so heavy maintenance jobs cannot overlap on the same drive.
    async fn pull_drive_full_tree_two_phase(
        &self,
        drive_id: &str,
        existing_job_id: Option<&str>,
        continue_calibrate: bool,
        defer_window_token: bool,
        maintenance_lock_held: bool,
    ) -> Result<Option<TreeRebuildOutcome>> {
        self.pull_drive_full_tree_two_phase_with_control(
            drive_id,
            existing_job_id,
            continue_calibrate,
            defer_window_token,
            maintenance_lock_held,
            None,
        )
        .await
    }

    async fn pull_drive_full_tree_two_phase_with_control(
        &self,
        drive_id: &str,
        existing_job_id: Option<&str>,
        continue_calibrate: bool,
        defer_window_token: bool,
        maintenance_lock_held: bool,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<Option<TreeRebuildOutcome>> {
        let _maint_guard = if maintenance_lock_held {
            None
        } else {
            let maint_lock = self.maintenance_lock_for_drive(drive_id);
            Some(lock_mutex_owned_cancellable(maint_lock, parent_ctrl).await?)
        };

        let drive_id_owned = drive_id.to_string();
        let (drive, acc) = self
            .db
            .run_blocking(move |db| {
                let drive = db
                    .get_drive(&drive_id_owned)?
                    .ok_or_else(|| anyhow!("Drive '{}' not found", drive_id_owned))?;
                let acc = db
                    .get_account(&drive.account_id)?
                    .ok_or_else(|| anyhow!("Google account '{}' not found", drive.account_id))?;
                Ok((drive, acc))
            })
            .await?;
        let initial_db_token = drive.start_page_token.clone();

        // Phase 1a: Pull Google Drive listing pages WITHOUT holding `drive_locks`.
        let t0 = Instant::now();
        let Some((token_before, nodes, job_id, _owned_guard)) = self
            .fetch_drive_tree_pages_controlled(
                &drive,
                &acc,
                existing_job_id,
                continue_calibrate,
                parent_ctrl,
            )
            .await?
        else {
            return Ok(None);
        };

        // Phase 1b (unlocked) + Phase 2 (single atomic `drive_locks` SQLite commit, zero network I/O).
        // Fetching window changes BEFORE `replace_drive_tree` guarantees no concurrent incremental sync
        // can interleave between `replace_drive_tree` and window staging/commit.
        let lock = self.lock_for_drive(drive_id);
        const MAX_WINDOW_ATTEMPTS: usize = 3;
        for attempt in 0..MAX_WINDOW_ATTEMPTS {
            if self
                .get_job_control(&job_id)
                .map(|c| c.is_cancelled())
                .unwrap_or(false)
            {
                self.emit_log(
                    "WARN",
                    "TreeSync",
                    format!(
                        "网盘 '{}' 全量拉取已手动停止，原有目录树与游标保持不变",
                        drive.drive_name
                    ),
                );
                return Ok(None);
            }
            let drive_id_pre = drive_id.to_string();
            let (cur_drive_pre, watch_acc) = self
                .db
                .run_blocking(move |db| {
                    let cur_drive_pre = db.get_drive(&drive_id_pre)?.ok_or_else(|| {
                        anyhow!("Drive '{}' was deleted during full-tree pull", drive_id_pre)
                    })?;
                    let cur_acc = db
                        .get_account(&cur_drive_pre.account_id)?
                        .ok_or_else(|| {
                            anyhow!("Google account '{}' not found", cur_drive_pre.account_id)
                        })?;
                    let watch_acc =
                        if cur_drive_pre.effective_watch_account_id() != cur_drive_pre.account_id {
                            db.get_account(cur_drive_pre.effective_watch_account_id())?
                                .unwrap_or_else(|| cur_acc.clone())
                        } else {
                            cur_acc.clone()
                        };
                    Ok((cur_drive_pre, watch_acc))
                })
                .await?;
            let token_before_1b = cur_drive_pre.start_page_token.clone();

            // Phase 1b: Catch up any changes that occurred during the full-tree listing window OUTSIDE `drive_locks`.
            let window_fetch_res = self
                .gdrive
                .fetch_incremental_changes(
                    &watch_acc,
                    &cur_drive_pre.drive_id,
                    cur_drive_pre.is_team_drive,
                    &token_before,
                )
                .await;

            // Phase 2: Acquire `drive_locks` ONCE for atomic base tree + window staging/commit.
            let job_ctrl = self.get_job_control(&job_id);
            let active_ctrl = job_ctrl.as_deref().or(parent_ctrl);
            let _guard = lock_mutex_cancellable(&lock, active_ctrl).await?;
            if self
                .get_job_control(&job_id)
                .map(|c| c.is_cancelled())
                .unwrap_or(false)
            {
                self.emit_log(
                    "WARN",
                    "TreeSync",
                    format!(
                        "网盘 '{}' 全量拉取已手动停止，原有目录树与游标保持不变",
                        drive.drive_name
                    ),
                );
                return Ok(None);
            }

            // Re-fetch DriveRecord under `drive_locks` in case it was edited, deleted, or advanced
            // by a concurrent incremental sync during Phase 1a/1b.
            let mut latest_drive = self
                .db
                .get_drive(drive_id)
                .await?
                .ok_or_else(|| anyhow!("Drive '{}' was deleted during full-tree pull", drive_id))?;

            let changed_during_1b = latest_drive.start_page_token != token_before_1b;
            if changed_during_1b && attempt + 1 < MAX_WINDOW_ATTEMPTS {
                // A concurrent incremental sync advanced `start_page_token` during Phase 1b;
                // drop `drive_locks` and re-fetch Phase 1b so `T_win >= latest_drive.start_page_token`.
                drop(_guard);
                continue;
            }

            let concurrent_sync_during_pull = !latest_drive.start_page_token.is_empty()
                && latest_drive.start_page_token != initial_db_token;

            // CRITICAL data-integrity invariant:
            // Never commit `replace_drive_tree(nodes @ token_before)` with `start_page_token = T_adv > token_before`
            // unless `[token_before -> T_win >= T_adv]` is atomically applied into `gd_nodes` under THIS
            // same `drive_locks` section. If a concurrent incremental sync advanced `start_page_token`
            // during Phase 1a/1b and we do NOT have a verified `[token_before -> T_win >= T_adv]` window
            // fetch (because `changed_during_1b` exhausted retries or `window_fetch_res` failed), abort
            // WITHOUT clobbering `gd_nodes` so existing nodes and `start_page_token = T_adv` remain intact.
            if concurrent_sync_during_pull || changed_during_1b {
                if changed_during_1b {
                    let msg = format!(
                        "网盘 '{}' 并发增量同步在窗口拉取期间持续推进游标 (Token={})，为防止目录树丢失窗口变更已中止本次覆盖，原有目录树与游标保持不变",
                        latest_drive.drive_name, latest_drive.start_page_token
                    );
                    self.emit_log("WARN", "TreeSync", &msg);
                    bail!("{}", msg);
                }
                let (win_token, raw_window_changes) = match window_fetch_res {
                    Ok(pair) => pair,
                    Err(e) => {
                        let msg = format!(
                            "网盘 '{}' 并发增量同步已推进游标至 {}，但建树窗口变更补齐失败 ({})；为防止目录树丢失变更已中止本次覆盖，原有目录树与游标保持不变",
                            latest_drive.drive_name, latest_drive.start_page_token, e
                        );
                        self.emit_log("WARN", "TreeSync", &msg);
                        bail!("{}", msg);
                    }
                };

                // We have a verified `[token_before -> T_win >= T_adv]` delta fetched strictly AFTER
                // `T_adv` was committed to SQLite (`!changed_during_1b`). Commit `replace_drive_tree`
                // AND immediately apply the window changes into `gd_nodes` (`defer_window_token = false`)
                // inside this SAME `drive_locks` section so `gd_nodes` and `start_page_token` are both
                // atomically at `T_win >= T_adv` with zero unlocked gap.
                let base_commit_token = latest_drive.start_page_token.clone();
                let safe_win_token =
                    if win_token.is_empty() || win_token == token_before {
                        base_commit_token.clone()
                    } else {
                        win_token
                    };

                self.update_job_progress(
                    &job_id,
                    format!("正在写入 SQLite ({} 节点) 与原子补齐窗口变更...", nodes.len()),
                    nodes.len(),
                    Some(nodes.len()),
                );

                latest_drive.start_page_token = base_commit_token.clone();
                let drive_for_write = latest_drive.clone();
                self.db
                    .run_blocking_write(move |db| db.replace_drive_tree(&drive_for_write, &nodes))
                    .await?;

                let mut outcome = self
                    .commit_tree_pull_window_locked(
                        latest_drive,
                        t0,
                        base_commit_token,
                        false, // MUST NOT defer: atomically apply `[token_before -> T_win]` under this `drive_locks` hold
                        Ok((safe_win_token, raw_window_changes)),
                    )
                    .await?;
                outcome.needs_reconcile = true;
                outcome.has_unresolved_delete = true;
                return Ok(Some(outcome));
            }

            // No concurrent incremental sync advanced `start_page_token` during Phase 1a/1b.
            // `gd_nodes` and `start_page_token` both start consistently at `token_before`.
            let base_commit_token = token_before.clone();

            self.update_job_progress(
                &job_id,
                format!("正在写入 SQLite ({} 节点) 与补齐窗口变更...", nodes.len()),
                nodes.len(),
                Some(nodes.len()),
            );

            latest_drive.start_page_token = base_commit_token.clone();
            let drive_for_write = latest_drive.clone();
            self.db
                .run_blocking_write(move |db| db.replace_drive_tree(&drive_for_write, &nodes))
                .await?;

            let outcome = self
                .commit_tree_pull_window_locked(
                    latest_drive,
                    t0,
                    base_commit_token,
                    defer_window_token,
                    window_fetch_res,
                )
                .await?;
            return Ok(Some(outcome));
        }
        unreachable!("pull_drive_full_tree_two_phase retry loop always returns on final attempt")
    }

    /// Caller MUST hold `self.lock_for_drive(&drive.drive_id)`!
    /// Verifies `start_page_token == token_before` (CAS) before staging or committing window changes
    /// fetched outside `drive_locks`, preventing stale window catch-up from regressing a cursor
    /// already advanced by a concurrent sync.
    async fn commit_tree_pull_window_locked(
        &self,
        drive: DriveRecord,
        t0: Instant,
        token_before: String,
        defer_window_token: bool,
        window_fetch_res: Result<(String, Vec<DriveChangeEntry>)>,
    ) -> Result<TreeRebuildOutcome> {
        let mut window_change_count = 0usize;
        let mut rclone_hints: Vec<RcloneRefreshHint> = Vec::new();
        let mut changed_paths: Vec<String> = Vec::new();
        let mut has_unresolved_delete = false;
        let mut pending_window_token: Option<String> = None;
        let mut deferred_window_changes: Vec<DriveChangeEntry> = Vec::new();

        let cur_drive = self
            .db
            .get_drive(&drive.drive_id)
            .await?
            .ok_or_else(|| anyhow!("Drive '{}' was deleted during window catchup", drive.drive_id))?;

        if cur_drive.start_page_token != token_before {
            self.emit_log(
                "INFO",
                "TreeSync",
                format!(
                    "网盘 '{}' 建树窗口期游标已被并发同步推进 ({} -> {})，跳过重复窗口提交",
                    cur_drive.drive_name, token_before, cur_drive.start_page_token
                ),
            );
        } else {
            match window_fetch_res {
                Ok((new_token, raw_window_changes)) => {
                    if !raw_window_changes.is_empty() {
                        let coalesced = Self::coalesce_raw_changes(raw_window_changes);
                        window_change_count = coalesced.len();
                        if defer_window_token {
                            // Stage read-only without mutating `gd_nodes` so `gd_nodes` and
                            // `gd_drives.start_page_token` remain consistently at `token_before`
                            // across the unlocked Rclone/mount-check gap (no split-brain).
                            let preview_input = coalesced.clone();
                            let (_overlay, hints, paths, unresolved_del) = self
                                .db
                                .run_blocking(move |db| Self::stage_window_changes(&db, preview_input))
                                .await?;
                            rclone_hints = hints;
                            changed_paths = paths;
                            has_unresolved_delete = unresolved_del;
                            deferred_window_changes = coalesced;
                            if !new_token.is_empty() && new_token != token_before {
                                pending_window_token = Some(new_token);
                            }
                        } else {
                            let token_to_commit_owned =
                                if !new_token.is_empty() && new_token != token_before {
                                    Some(new_token.clone())
                                } else {
                                    None
                                };
                            let drive_id_owned = drive.drive_id.clone();
                            let (hints, paths, unresolved_del) = self
                                .db
                                .run_blocking_write(move |db| {
                                    Self::apply_window_changes_to_db(
                                        &db,
                                        &drive_id_owned,
                                        coalesced,
                                        token_to_commit_owned.as_deref(),
                                    )
                                })
                                .await?;
                            rclone_hints = hints;
                            changed_paths = paths;
                            has_unresolved_delete = unresolved_del;
                        }
                    } else if !new_token.is_empty() && new_token != token_before {
                        self.db
                            .refresh_drive_stats_and_token(&drive.drive_id, &new_token)
                            .await?;
                    }
                }
                Err(e) => {
                    self.emit_log(
                        "WARN",
                        "TreeSync",
                        format!(
                            "网盘 '{}' 建树后置游标补齐暂未成功（将在下轮增量同步追平）: {}",
                            drive.drive_name, e
                        ),
                    );
                }
            }
        }

        let updated = self
            .db
            .get_drive(&drive.drive_id)
            .await?
            .ok_or_else(|| anyhow!("Drive missing after save"))?;

        self.emit_log(
            "SUCCESS",
            "TreeSync",
            format!(
                "网盘 '{}' 目录树更新完成：{} 节点，窗口期并发变更 {} 条，耗时 {:.2}s，Token={}",
                updated.drive_name,
                updated.total_nodes,
                window_change_count,
                t0.elapsed().as_secs_f64(),
                updated.start_page_token
            ),
        );

        Ok(TreeRebuildOutcome {
            drive: updated,
            token_before,
            window_change_count,
            needs_reconcile: false,
            rclone_hints,
            changed_paths,
            has_unresolved_delete,
            pending_window_token,
            deferred_window_changes,
        })
    }

    /// Read-only staging of window changes against `db` without mutating SQLite.
    fn stage_window_changes(
        db: &BlockingReadDb,
        coalesced: Vec<DriveChangeEntry>,
    ) -> Result<(StagedTreeOverlay, Vec<RcloneRefreshHint>, Vec<String>, bool)> {
        let mut rclone_hints = Vec::new();
        let mut changed_paths = Vec::new();
        let mut has_unresolved_delete = false;

        let mut overlay = StagedTreeOverlay::default();
        let mut alive: Vec<(DriveChangeEntry, Option<String>, bool, String, i64)> = Vec::new();
        let mut deleted: Vec<(DriveChangeEntry, Option<String>, bool)> = Vec::new();

        let coalesced_ids: Vec<&str> = coalesced.iter().map(|ch| ch.file_id.as_str()).collect();
        let mut old_snapshots = db.get_nodes_with_paths_batch(&coalesced_ids)?;

        for ch in coalesced {
            let (old_node, old_path) = match old_snapshots.remove(&ch.file_id) {
                Some((n, p)) => (Some(n), p),
                None => (None, None),
            };
            let is_dir = ch
                .node
                .as_ref()
                .map(|n| n.is_dir)
                .or_else(|| old_node.as_ref().map(|o| o.is_dir))
                .unwrap_or(false);
            let (old_md5, old_size) = old_node
                .as_ref()
                .map(|o| (o.md5_checksum.clone(), o.size))
                .unwrap_or_default();
            if ch.removed_or_trashed {
                deleted.push((ch, old_path, is_dir));
            } else {
                alive.push((ch, old_path, is_dir, old_md5, old_size));
            }
        }

        for (ch, _, _, _, _) in &alive {
            if let Some(ref node) = ch.node {
                overlay.upsert(node.clone());
            }
        }
        for (ch, old_path, is_dir, old_md5, old_size) in alive {
            let new_path = if let Some(ref node) = ch.node {
                overlay.resolve_node_path_cached(db, &node.id)?
            } else {
                None
            };
            if is_pure_attribute_touch(
                is_dir,
                old_path.as_deref(),
                new_path.as_deref(),
                &old_md5,
                old_size,
                ch.node.as_ref(),
            ) {
                continue;
            }
            if let Some(op) = old_path {
                changed_paths.push(op.clone());
                rclone_hints.push(RcloneRefreshHint {
                    path: op,
                    is_dir,
                    is_deleted: true,
                });
            }
            if let Some(np) = new_path {
                changed_paths.push(np.clone());
                rclone_hints.push(RcloneRefreshHint {
                    path: np,
                    is_dir,
                    is_deleted: false,
                });
            }
        }

        for (ch, old_path, is_dir) in deleted {
            if let Some(op) = old_path {
                changed_paths.push(op.clone());
                rclone_hints.push(RcloneRefreshHint {
                    path: op,
                    is_dir,
                    is_deleted: true,
                });
                if is_dir {
                    overlay.mark_deleted_dir(ch.file_id);
                } else {
                    overlay.mark_deleted_file(ch.file_id);
                }
            } else {
                // File vanished before full-tree paging reached it: must reconcile local disk!
                has_unresolved_delete = true;
                overlay.mark_deleted_file(ch.file_id);
            }
        }

        Ok((overlay, rclone_hints, changed_paths, has_unresolved_delete))
    }

    /// Caller MUST hold `self.lock_for_drive(drive_id)`!
    /// Compares current `gd_drives.start_page_token` against `expected_token_before`; if a
    /// concurrent incremental sync already advanced the cursor, skips applying stale deferred
    /// window changes and prevents overwriting `start_page_token` backwards.
    /// Returns `Ok(true)` if the cursor matched (and deferred changes/token were committed),
    /// or `Ok(false)` if another sync already advanced the cursor.
    async fn commit_deferred_window_changes_cas_locked(
        &self,
        drive_id: &str,
        drive_name: &str,
        expected_token_before: &str,
        deferred_window_changes: Vec<DriveChangeEntry>,
        pending_window_token: Option<&str>,
    ) -> Result<bool> {
        let cur_token = self
            .db
            .get_drive(drive_id)
            .await?
            .map(|d| d.start_page_token)
            .unwrap_or_default();
        if cur_token != expected_token_before {
            self.emit_log(
                "INFO",
                "TreeRebuildReconcile",
                format!(
                    "网盘 '{}' 建树窗口期已有并发增量同步将游标推进至 {}（原基准 {}），跳过重复应用窗口变更与回退游标",
                    drive_name, cur_token, expected_token_before
                ),
            );
            return Ok(false);
        }
        if !deferred_window_changes.is_empty() || pending_window_token.is_some() {
            let drive_id_owned = drive_id.to_string();
            let wtok_owned = pending_window_token.map(|s| s.to_string());
            self.db
                .run_blocking_write(move |db| {
                    Self::apply_window_changes_to_db(
                        &db,
                        &drive_id_owned,
                        deferred_window_changes,
                        wtok_owned.as_deref(),
                    )
                })
                .await?;
        }
        Ok(true)
    }

    /// Caller MUST NOT hold `self.lock_for_drive(drive_id)`!
    /// Never exposes SQLite split-brain (`gd_nodes @ T_win` vs `start_page_token @ T_0`):
    /// 1) Builds an in-memory read-only `StagedTreeOverlay` from `deferred_window_changes`
    ///    without mutating SQLite,
    /// 2) Reconciles every healthy task against the overlay (or against live `gd_nodes` if a
    ///    concurrent incremental sync already advanced the cursor) while holding each task's
    ///    `strm_dir_locks` and keeping `drive_locks` free during disk/metadata I/O, and
    /// 3) ONLY AFTER all healthy tasks succeed, acquires `drive_locks` and atomically commits
    ///    BOTH `deferred_window_changes` AND `pending_window_token` together in a single
    ///    CAS-checked SQLite transaction.
    #[allow(clippy::too_many_arguments)]
    #[cfg(test)]
    async fn reconcile_tree_rebuild_window(
        &self,
        drive_id: &str,
        drive_name: &str,
        expected_token_before: &str,
        deferred_window_changes: Vec<DriveChangeEntry>,
        pending_window_token: Option<&str>,
        healthy_tasks: Vec<SyncTask>,
        cfg: &AppConfig,
        allow_window_commit: bool,
    ) -> Result<(bool, Vec<PendingTaskDownstream>)> {
        self.reconcile_tree_rebuild_window_with_control(
            drive_id,
            drive_name,
            expected_token_before,
            deferred_window_changes,
            pending_window_token,
            healthy_tasks,
            cfg,
            allow_window_commit,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn reconcile_tree_rebuild_window_with_control(
        &self,
        drive_id: &str,
        drive_name: &str,
        expected_token_before: &str,
        deferred_window_changes: Vec<DriveChangeEntry>,
        pending_window_token: Option<&str>,
        healthy_tasks: Vec<SyncTask>,
        cfg: &AppConfig,
        allow_window_commit: bool,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<(bool, Vec<PendingTaskDownstream>)> {
        let lock = self.lock_for_drive(drive_id);

        // Step 1 (read-only): build an in-memory overlay of `deferred_window_changes` without
        // mutating `gd_nodes`, so `gd_nodes` and `start_page_token` remain consistent across
        // the unlocked task reconciliation phase.
        let window_overlay: Option<StagedTreeOverlay> =
            if allow_window_commit && !deferred_window_changes.is_empty() {
                let _guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                let cur_token = self
                    .db
                    .get_drive(drive_id)
                    .await?
                    .map(|d| d.start_page_token)
                    .unwrap_or_default();
                if cur_token == expected_token_before {
                    let preview_input = deferred_window_changes.clone();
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

        let mut pending_downstream: Vec<PendingTaskDownstream> = Vec::new();
        let mut reconcile_all_ok = true;
        for t in healthy_tasks {
            if let Some(p) = parent_ctrl {
                if p.is_cancelled() {
                    bail!("任务已取消");
                }
            }
            let linked_job = parent_ctrl.map(|p| {
                let g = self.begin_job(
                    "task_sync",
                    &t.id,
                    &t.name,
                    "建树并发对账",
                    "正在准备扫描...",
                );
                let jid = g.id().to_string();
                let ctrl = g.control();
                p.link_child(&ctrl);
                (g, jid, ctrl)
            });
            let existing_job_arg = linked_job
                .as_ref()
                .map(|(_, jid, ctrl)| (jid.clone(), ctrl.clone()));
            match Box::pin(self.run_task_full_sync_body_inner(
                t.clone(),
                cfg.clone(),
                SyncTriggerMode::FullTree,
                false,
                DuplicateStrmPolicy::Skip,
                Some("TreeRebuildReconcile"),
                true,
                existing_job_arg,
                None,
                false,
                window_overlay
                    .as_ref()
                    .map(|ov| (expected_token_before, ov)),
            ))
            .await
            {
                Ok((rep, pd)) => {
                    if let Some(pd) = pd {
                        pending_downstream.push(pd);
                    }
                    if rep.strm_created > 0
                        || rep.strm_deleted > 0
                        || rep.meta_downloaded > 0
                        || rep.meta_deleted_or_gc > 0
                    {
                        self.emit_log(
                            "SUCCESS",
                            "TreeRebuildReconcile",
                            format!(
                                "任务 '{}' 建树并发对账完成：+{} / -{} STRM，元数据 +{}/-{}",
                                rep.task_name,
                                rep.strm_created,
                                rep.strm_deleted,
                                rep.meta_downloaded,
                                rep.meta_deleted_or_gc
                            ),
                        );
                    }
                }
                Err(e) => {
                    if parent_ctrl.map(|p| p.is_cancelled()).unwrap_or(false) {
                        return Err(e);
                    }
                    reconcile_all_ok = false;
                    self.emit_log(
                        "ERROR",
                        "TreeRebuildReconcile",
                        format!("任务 '{}' 建树并发对账失败: {}", t.name, e),
                    );
                }
            }
        }

        // Step 3 (atomic CAS commit): commit BOTH `deferred_window_changes` AND `pending_window_token`
        // in one SQLite transaction ONLY if all healthy tasks succeeded and the cursor still matches.
        if allow_window_commit
            && (!deferred_window_changes.is_empty() || pending_window_token.is_some())
        {
            if reconcile_all_ok {
                let _guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                let _ = self
                    .commit_deferred_window_changes_cas_locked(
                        drive_id,
                        drive_name,
                        expected_token_before,
                        deferred_window_changes,
                        pending_window_token,
                    )
                    .await?;
            } else {
                self.emit_log(
                    "WARN",
                    "TreeRebuildReconcile",
                    format!(
                        "网盘 '{}' 建树窗口期部分任务对账失败，暂缓应用窗口变更与推进游标至 {}，待下轮增量自动补齐",
                        drive_name,
                        pending_window_token.unwrap_or(expected_token_before)
                    ),
                );
            }
        }

        Ok((reconcile_all_ok, pending_downstream))
    }

    /// Caller MUST hold `self.lock_for_drive(drive_id)`!
    /// When `allow_window_commit` is true and the drive cursor still matches `expected_token_before`,
    /// applies `deferred_window_changes` with `token_to_commit = None` first, then reconciles all
    /// `healthy_tasks` REGARDLESS of whether the CAS matched (because Phase 2 already replaced
    /// `gd_nodes` with the mid-flight listing snapshot, so a concurrent incremental sync that
    /// advanced the cursor to `T_newer >= T_win` could not emit deletes for already-absent nodes or
    /// creates for already-present nodes). Advances `start_page_token` to `pending_window_token`
    /// ONLY if `allow_window_commit && applied && reconcile_all_ok`.
    #[allow(clippy::too_many_arguments, dead_code)]
    async fn reconcile_tree_rebuild_window_locked(
        &self,
        drive_id: &str,
        drive_name: &str,
        expected_token_before: &str,
        deferred_window_changes: Vec<DriveChangeEntry>,
        pending_window_token: Option<&str>,
        healthy_tasks: Vec<SyncTask>,
        cfg: &AppConfig,
        allow_window_commit: bool,
    ) -> Result<(bool, Vec<PendingTaskDownstream>)> {
        let applied = if allow_window_commit {
            self.commit_deferred_window_changes_cas_locked(
                drive_id,
                drive_name,
                expected_token_before,
                deferred_window_changes,
                None,
            )
            .await?
        } else {
            false
        };

        let mut pending_downstream: Vec<PendingTaskDownstream> = Vec::new();
        let mut reconcile_all_ok = true;
        for t in healthy_tasks {
            match Box::pin(self.run_task_full_sync_body_locked(
                t.clone(),
                cfg.clone(),
                SyncTriggerMode::FullTree,
                false,
                DuplicateStrmPolicy::Skip,
                Some("TreeRebuildReconcile"),
                true,
                None,
                None,
            ))
            .await
            {
                Ok((rep, pd)) => {
                    if let Some(pd) = pd {
                        pending_downstream.push(pd);
                    }
                    if rep.strm_created > 0
                        || rep.strm_deleted > 0
                        || rep.meta_downloaded > 0
                        || rep.meta_deleted_or_gc > 0
                    {
                        self.emit_log(
                            "SUCCESS",
                            "TreeRebuildReconcile",
                            format!(
                                "任务 '{}' 建树并发对账完成：+{} / -{} STRM，元数据 +{}/-{}",
                                rep.task_name,
                                rep.strm_created,
                                rep.strm_deleted,
                                rep.meta_downloaded,
                                rep.meta_deleted_or_gc
                            ),
                        );
                    }
                }
                Err(e) => {
                    reconcile_all_ok = false;
                    self.emit_log(
                        "ERROR",
                        "TreeRebuildReconcile",
                        format!("任务 '{}' 建树并发对账失败: {}", t.name, e),
                    );
                }
            }
        }

        if allow_window_commit && applied {
            if let Some(wtok) = pending_window_token {
                if reconcile_all_ok {
                    let drive_id_owned = drive_id.to_string();
                    let wtok_owned = wtok.to_string();
                    self.db
                        .run_blocking_write(move |db| {
                            db.refresh_drive_stats_and_token(&drive_id_owned, &wtok_owned)
                        })
                        .await?;
                } else {
                    self.emit_log(
                        "WARN",
                        "TreeRebuildReconcile",
                        format!(
                            "网盘 '{}' 建树窗口期部分任务对账失败，暂缓推进游标至 {}，待下轮增量自动补齐",
                            drive_name, wtok
                        ),
                    );
                }
            }
        }

        Ok((reconcile_all_ok, pending_downstream))
    }

    fn apply_window_changes_to_db(
        db: &BlockingWriteDb,
        drive_id: &str,
        coalesced: Vec<DriveChangeEntry>,
        token_to_commit: Option<&str>,
    ) -> Result<(Vec<RcloneRefreshHint>, Vec<String>, bool)> {
        let (overlay, rclone_hints, changed_paths, has_unresolved_delete) =
            Self::stage_window_changes(db, coalesced)?;
        let ordered = overlay.ordered_upserts();
        db.commit_incremental_batch(
            drive_id,
            &ordered,
            &overlay.deleted_dir_ids,
            &overlay.deleted_file_ids,
            token_to_commit,
        )?;

        Ok((rclone_hints, changed_paths, has_unresolved_delete))
    }

    fn select_affected_tasks_for_window_changes(
        tasks: &[SyncTask],
        drive_name: &str,
        changed_paths: &[String],
        has_unresolved_delete: bool,
    ) -> Vec<SyncTask> {
        if has_unresolved_delete {
            return tasks.to_vec();
        }
        tasks
            .iter()
            .filter(|t| {
                let mappings = t.effective_mappings();
                mappings.iter().any(|m| {
                    let prefix = Self::normalize_monitor_prefix(drive_name, &m.cloud_path);
                    changed_paths
                        .iter()
                        .any(|cp| Self::strip_monitor_scope(cp, &prefix).is_some())
                })
            })
            .cloned()
            .collect()
    }

    pub async fn run_drive_incremental_sync(
        &self,
        drive_id: &str,
        trigger_source: &str,
        dry_run: bool,
    ) -> Result<Vec<SyncExecutionStats>> {
        self.run_drive_incremental_sync_with_control(drive_id, trigger_source, dry_run, None)
            .await
    }

    pub async fn run_drive_incremental_sync_with_control(
        &self,
        drive_id: &str,
        trigger_source: &str,
        dry_run: bool,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<Vec<SyncExecutionStats>> {
        self.run_drive_incremental_sync_with_job(drive_id, trigger_source, dry_run, None, parent_ctrl)
            .await
    }

    /// Runs incremental sync for a drive while holding `drive_locks` ONLY for SQLite/STRM
    /// state mutations and cursor advancement (never across full-tree pulls, Rclone/Alist waits,
    /// or downstream Emby/webhook/broadcast dispatch).
    /// Caller MUST NOT hold `self.lock_for_drive(drive_id)`.
    async fn run_drive_incremental_sync_with_job(
        &self,
        drive_id: &str,
        trigger_source: &str,
        dry_run: bool,
        existing_job_id: Option<&str>,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<Vec<SyncExecutionStats>> {
        if parent_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
            bail!("任务已取消");
        }
        let drive_id_owned = drive_id.to_string();
        let (initial_drive, tasks) = self
            .db
            .run_blocking(move |db| {
                let initial_drive = db
                    .get_drive(&drive_id_owned)?
                    .ok_or_else(|| anyhow!("Drive '{}' not found", drive_id_owned))?;
                let tasks: Vec<SyncTask> = db
                    .list_tasks()?
                    .into_iter()
                    .filter(|t| t.enabled && t.drive_id == drive_id_owned)
                    .collect();
                Ok((initial_drive, tasks))
            })
            .await?;
        let cfg = self.db.load_config()?;

        // Pre-flight mount health check OUTSIDE `drive_locks` BEFORE mutating SQLite or advancing start_page_token
        if !dry_run {
            let mut mount_err_reports = Vec::new();
            for task in &tasks {
                if let Err(e) = self.ensure_task_mount_healthy(task, &cfg).await {
                    let mut err_rep = SyncExecutionStats {
                        task_id: task.id.clone(),
                        task_name: task.name.clone(),
                        mode: trigger_source.to_string(),
                        dry_run,
                        ..Default::default()
                    };
                    err_rep.errors.push(e.to_string());
                    mount_err_reports.push(err_rep);
                }
            }
            if !mount_err_reports.is_empty() {
                self.emit_log(
                    "WARN",
                    "MountGuard",
                    format!(
                        "网盘 '{}' 存在掉盘拦截任务，本次暂不推进游标，待挂载恢复后自动重放",
                        initial_drive.drive_name
                    ),
                );
                return Ok(mount_err_reports);
            }
        }

        // Only surface manual/workflow/task incremental runs in active_jobs (or reuse caller's job_id)
        // so silent sub-second RealtimeWebhook / IntervalPoll updates do not flash the UI banner.
        let show_inc_job = existing_job_id.is_none()
            && matches!(
                trigger_source,
                "ManualIncremental" | "WorkflowIncremental" | "TaskIncremental"
            );
        let inc_job = if show_inc_job {
            let g = self.begin_job(
                "drive_inc",
                &initial_drive.drive_id,
                &initial_drive.drive_name,
                if dry_run { "增量演练" } else { "增量同步" },
                "正在拉取云端增量变更...",
            );
            if let Some(p) = parent_ctrl {
                p.link_child(&g.control());
            }
            Some(g)
        } else {
            None
        };
        let inc_job_id: Option<String> = existing_job_id
            .map(|s| s.to_string())
            .or_else(|| inc_job.as_ref().map(|g| g.id().to_string()));
        if let Some(ref jid) = inc_job_id {
            self.update_job_progress(jid, "正在拉取云端增量变更...".to_string(), 0, None);
        }

        // Serialize overlapping incremental runs on the same drive so dropping `drive_locks`
        // across an Rclone barrier wait never causes a thundering herd of duplicate `[T0 -> T1]`
        // fetches/refreshes, while still keeping `drive_locks` free for other drive operations.
        let inc_lock = self.incremental_lock_for_drive(drive_id);
        let mut inc_guard = Some(lock_mutex_cancellable(&inc_lock, parent_ctrl).await?);
        let lock = self.lock_for_drive(drive_id);

        const MAX_CAS_ATTEMPTS: usize = 3;
        for _attempt in 0..MAX_CAS_ATTEMPTS {
            // Short locked snapshot read: read drive & account credentials, then immediately drop `drive_locks`
            // before paginating Google Drive changes.
            let (drive, acc, watch_acc) = {
                let _drive_guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                let drive_id_owned = drive_id.to_string();
                self.db
                    .run_blocking(move |db| {
                        let drive = db
                            .get_drive(&drive_id_owned)?
                            .ok_or_else(|| anyhow!("Drive '{}' not found", drive_id_owned))?;
                        let acc = db
                            .get_account(&drive.account_id)?
                            .ok_or_else(|| {
                                anyhow!("Google account '{}' not found", drive.account_id)
                            })?;
                        let watch_acc = if drive.effective_watch_account_id() != drive.account_id {
                            db.get_account(drive.effective_watch_account_id())?
                                .unwrap_or_else(|| acc.clone())
                        } else {
                            acc.clone()
                        };
                        Ok((drive, acc, watch_acc))
                    })
                    .await?
            };
            let base_token = drive.start_page_token.clone();

            // Guard against massive single-threaded `changes.list` backlogs (e.g. >20,000 changes after bulk dedupe/move)
            let max_inc_pages = if !dry_run && drive.is_team_drive {
                Some(20usize)
            } else {
                None
            };
            // Fetch incremental changes OUTSIDE `drive_locks` while `drive_incremental_locks` serializes overlapping runs.
            let fetch_res = self
                .gdrive
                .fetch_incremental_changes_with_progress(
                    &watch_acc,
                    &drive.drive_id,
                    drive.is_team_drive,
                    &base_token,
                    max_inc_pages,
                    |pages, cnt| {
                        if let Some(ref jid) = inc_job_id {
                            self.update_job_progress(
                                jid,
                                format!("正在拉取云端增量变更：第 {} 页（累计 {} 条）...", pages, cnt),
                                cnt,
                                None,
                            );
                        } else if pages == 3 || pages % 5 == 0 {
                            self.emit_log(
                                "INFO",
                                trigger_source,
                                format!(
                                    "网盘 '{}' 正在追平大量云端变更：已拉取第 {} 页（累计 {} 条）...",
                                    drive.drive_name, pages, cnt
                                ),
                            );
                        }
                    },
                )
                .await;

            let (new_token, raw_changes) = match fetch_res {
                Ok(pair) => pair,
                Err(e) if e.to_string().contains("INCREMENTAL_BACKLOG_OVERFLOW") => {
                    crate::metrics::record_sync_incremental_overflow();
                    if trigger_source == "PreTreeSyncCatchup" {
                        return Err(e);
                    }
                    self.emit_log(
                        "WARN",
                        trigger_source,
                        format!(
                            "网盘 '{}' 待追平云端变更超过 20,000 条（{}），自动切换为多流并发重建目录树以快速推进游标...",
                            drive.drive_name, e
                        ),
                    );
                    if let Some(ref jid) = inc_job_id {
                        self.update_job_progress(
                            jid,
                            "待追平变更超 2 万条，切换为多流并发重建目录树...".to_string(),
                            0,
                            None,
                        );
                    }
                    // Release `drive_incremental_locks` BEFORE two-phase lockless full-tree pull
                    // (preserves lock ordering with `drive_maintenance_locks`)!
                    drop(inc_guard.take());
                    let _ = self
                        .pull_drive_full_tree_two_phase_with_control(
                            drive_id,
                            inc_job_id.as_deref(),
                            false,
                            false,
                            false,
                            parent_ctrl,
                        )
                        .await?
                        .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;
                    let mut reconciled = Vec::new();
                    for t in &tasks {
                        if parent_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
                            bail!("任务已取消");
                        }
                        if let Some(ref jid) = inc_job_id {
                            self.update_job_progress(
                                jid,
                                format!("目录树重建完成，正在对账任务「{}」...", t.name),
                                0,
                                None,
                            );
                        }
                        let task_existing_job = inc_job_id
                            .as_ref()
                            .and_then(|jid| self.get_job_control(jid).map(|c| (jid.clone(), c)));
                        match Box::pin(self.run_task_full_sync_core(
                            &t.id,
                            SyncTriggerMode::FullTree,
                            false,
                            false,
                            DuplicateStrmPolicy::Skip,
                            Some("TreeRebuildReconcile"),
                            true,
                            task_existing_job,
                        ))
                        .await
                        {
                            Ok(st) => reconciled.push(st),
                            Err(err) => {
                                self.emit_log(
                                    "WARN",
                                    trigger_source,
                                    format!(
                                        "网盘 '{}' 溢出重建后对账任务 '{}' 失败: {}",
                                        drive.drive_name, t.name, err
                                    ),
                                );
                            }
                        }
                    }
                    return Ok(reconciled);
                }
                Err(e) => return Err(e),
            };

            if raw_changes.is_empty() {
                if !dry_run && new_token != base_token {
                    let _drive_guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                    let cur_token = self
                        .db
                        .get_drive(drive_id)
                        .await?
                        .map(|d| d.start_page_token)
                        .unwrap_or_default();
                    if cur_token != base_token {
                        continue;
                    }
                    self.db
                        .refresh_drive_stats_and_token(drive_id, &new_token)
                        .await?;
                }
                self.emit_log(
                    "INFO",
                    trigger_source,
                    format!("网盘 '{}' 无新增变更 (Token={})", drive.drive_name, new_token),
                );
                return Ok(Vec::new());
            }

            let raw_len = raw_changes.len();
            // Pass 1: Filter self-uploads + coalesce + snapshot old_node/old_path under a short `drive_locks` read
            struct StagedChange {
                entry: DriveChangeEntry,
                is_dir: bool,
                old_path: Option<String>,
                old_parent_id: String,
                old_name: String,
                old_md5: String,
                old_size: i64,
            }
            let (coalesced_len, mut staged_alive, mut staged_deleted, cas_ok_pass1) = {
                let _drive_guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                let drive_id_owned = drive_id.to_string();
                let base_token_owned = base_token.clone();
                self.db
                    .run_blocking(move |db| {
                        let cur_token = db
                            .get_drive(&drive_id_owned)?
                            .map(|d| d.start_page_token)
                            .unwrap_or_default();
                        if cur_token != base_token_owned {
                            return Ok((0usize, Vec::new(), Vec::new(), false));
                        }
                        let self_upload_ids: Vec<&str> = raw_changes
                            .iter()
                            .filter_map(|ch| ch.node.as_ref().map(|n| n.id.as_str()))
                            .collect();
                        let self_uploads = db
                            .get_self_upload_md5s_batch(&self_upload_ids)
                            .unwrap_or_default();
                        let filtered_raw: Vec<DriveChangeEntry> = raw_changes
                            .into_iter()
                            .filter(|ch| {
                                if let Some(ref n) = ch.node {
                                    !BlockingReadDb::is_self_upload_match(
                                        &self_uploads,
                                        &n.id,
                                        &n.md5_checksum,
                                    )
                                } else {
                                    true
                                }
                            })
                            .collect();
                        let coalesced = Self::coalesce_raw_changes(filtered_raw);
                        let coalesced_len = coalesced.len();
                        let coalesced_ids: Vec<&str> =
                            coalesced.iter().map(|ch| ch.file_id.as_str()).collect();
                        let mut old_snapshots = db.get_nodes_with_paths_batch(&coalesced_ids)?;
                        let mut staged_alive: Vec<StagedChange> = Vec::new();
                        let mut staged_deleted: Vec<StagedChange> = Vec::new();
                        for ch in coalesced {
                            let (old_node, old_path) = match old_snapshots.remove(&ch.file_id) {
                                Some((n, p)) => (Some(n), p),
                                None => (None, None),
                            };
                            let is_dir = ch
                                .node
                                .as_ref()
                                .map(|n| n.is_dir)
                                .or_else(|| old_node.as_ref().map(|o| o.is_dir))
                                .unwrap_or(false);
                            let (old_parent_id, old_name, old_md5, old_size) = old_node
                                .as_ref()
                                .map(|o| {
                                    (
                                        o.parent_id.clone(),
                                        o.name.clone(),
                                        o.md5_checksum.clone(),
                                        o.size,
                                    )
                                })
                                .unwrap_or_default();

                            let sc = StagedChange {
                                entry: ch,
                                is_dir,
                                old_path,
                                old_parent_id,
                                old_name,
                                old_md5,
                                old_size,
                            };
                            if sc.entry.removed_or_trashed {
                                staged_deleted.push(sc);
                            } else {
                                staged_alive.push(sc);
                            }
                        }
                        Ok((coalesced_len, staged_alive, staged_deleted, true))
                    })
                    .await?
            };
            if !cas_ok_pass1 {
                continue;
            }
            if let Some(ref jid) = inc_job_id {
                self.update_job_progress(
                    jid,
                    format!("正在处理 {} 条归并变更...", coalesced_len),
                    0,
                    Some(coalesced_len),
                );
            }

            self.emit_log(
                "INFO",
                trigger_source,
                format!(
                    "网盘 '{}' 收到 {} 条变更（归并后 {} 条），开始两阶段路径解析...",
                    drive.drive_name, raw_len, coalesced_len
                ),
            );

            // Pass 2: Stage all alive nodes in memory overlay (ZERO SQLite writes before tasks finish)
            staged_alive.sort_by_key(|sc| !sc.is_dir);
            let mut overlay = StagedTreeOverlay::default();
            for sc in &staged_alive {
                if let Some(ref node) = sc.entry.node {
                    overlay.upsert(node.clone());
                }
            }

            // Active ancestor backfill OUTSIDE `drive_locks` for orphan nodes whose parent directory is missing from local tree.
            // Batch initial path resolution into a single run_blocking call to avoid N+1 spawn_blocking loops.
            const MAX_BACKFILL_CALLS_PER_BATCH: usize = 64;
            const MAX_BACKFILL_HOPS_PER_NODE: usize = 32;
            let mut backfill_calls = 0usize;
            let mut backfilled_ancestors = 0usize;
            let mut failed_parent_ids: HashSet<String> = HashSet::new();

            let initial_node_ids: Vec<Option<String>> = staged_alive
                .iter()
                .map(|sc| sc.entry.node.as_ref().map(|n| n.id.clone()))
                .collect();
            let (mut overlay, initial_paths) = {
                let ids = initial_node_ids.clone();
                self.db
                    .run_blocking(move |bdb| {
                        let paths = overlay.resolve_node_paths_batch_cached(&bdb, &ids)?;
                        Ok((overlay, paths))
                    })
                    .await?
            };

            for (idx, sc) in staged_alive.iter().enumerate() {
                let Some(ref node) = sc.entry.node else {
                    continue;
                };
                if initial_paths.get(idx).and_then(|p| p.as_ref()).is_some() {
                    continue;
                }
                let mut cur_pid = node.parent_id.clone();
                let mut hops = 0usize;
                while !cur_pid.is_empty()
                    && cur_pid != drive.drive_id
                    && hops < MAX_BACKFILL_HOPS_PER_NODE
                    && backfill_calls < MAX_BACKFILL_CALLS_PER_BATCH
                {
                    let drive_id_q = drive.drive_id.clone();
                    let cur_pid_q = cur_pid.clone();
                    let failed_q = failed_parent_ids.clone();
                    let remaining_hops = MAX_BACKFILL_HOPS_PER_NODE - hops;
                    let (ov_back, missing_pid, walked_hops) = self
                        .db
                        .run_blocking(move |bdb| {
                            let (missing, walked) = overlay.find_first_missing_ancestor(
                                &bdb,
                                &drive_id_q,
                                &cur_pid_q,
                                remaining_hops,
                                &failed_q,
                            )?;
                            Ok((overlay, missing, walked))
                        })
                        .await?;
                    overlay = ov_back;
                    hops += walked_hops;
                    let Some(fetch_pid) = missing_pid else {
                        break;
                    };
                    backfill_calls += 1;
                    match self
                        .gdrive
                        .fetch_file_node_by_id(&watch_acc, &drive.drive_id, drive.is_team_drive, &fetch_pid)
                        .await
                    {
                        Ok(Some(parent_node)) => {
                            let next_pid = parent_node.parent_id.clone();
                            overlay.upsert_backfilled_ancestor(parent_node);
                            backfilled_ancestors += 1;
                            cur_pid = next_pid;
                            hops += 1;
                        }
                        Ok(None) | Err(_) => {
                            failed_parent_ids.insert(fetch_pid);
                            break;
                        }
                    }
                }
            }
            if backfilled_ancestors > 0 && !dry_run {
                self.emit_log(
                    "INFO",
                    "TreeHealth",
                    format!(
                        "网盘 '{}' 增量更新主动回查补齐了 {} 个缺失祖先目录节点",
                        drive.drive_name, backfilled_ancestors
                    ),
                );
            }

            // Pass 2b & Pass 3: Resolve new paths and stage deletes parent-first under a short `drive_locks` read
            staged_deleted.sort_by(|a, b| {
                let la = a.old_path.as_deref().map(|s| s.len()).unwrap_or(usize::MAX);
                let lb = b.old_path.as_deref().map(|s| s.len()).unwrap_or(usize::MAX);
                la.cmp(&lb)
            });
            let (resolved_changes, orphan_alive_count, cas_ok_pass3) = {
                let _drive_guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                let mut deleted_dir_ancestors: Vec<String> = Vec::new();
                let mut kept_deleted = Vec::with_capacity(staged_deleted.len());
                let mut deleted_dir_ids_to_count: Vec<String> = Vec::new();
                for sc in staged_deleted {
                    let Some(ref op) = sc.old_path else {
                        // Created & trashed within one debounce window (never existed in tree) -> clean no-op
                        continue;
                    };
                    if deleted_dir_ancestors
                        .iter()
                        .any(|anc| is_strict_descendant_path(op, anc))
                    {
                        continue;
                    }
                    if sc.is_dir {
                        deleted_dir_ids_to_count.push(sc.entry.file_id.clone());
                        overlay.mark_deleted_dir(sc.entry.file_id.clone());
                        deleted_dir_ancestors.push(op.clone());
                    } else {
                        overlay.mark_deleted_file(sc.entry.file_id.clone());
                    }
                    kept_deleted.push(sc);
                }
                let drive_id_owned = drive_id.to_string();
                let base_token_owned = base_token.clone();
                let (ov_back, cas_ok, final_paths, deleted_subtree_counts) = self
                    .db
                    .run_blocking(move |bdb| {
                        let cur_token = bdb
                            .get_drive(&drive_id_owned)?
                            .map(|d| d.start_page_token)
                            .unwrap_or_default();
                        if cur_token != base_token_owned {
                            return Ok((overlay, false, Vec::new(), HashMap::new()));
                        }
                        let final_paths =
                            overlay.resolve_node_paths_batch_cached(&bdb, &initial_node_ids)?;
                        let mut counts = HashMap::with_capacity(deleted_dir_ids_to_count.len());
                        for fid in deleted_dir_ids_to_count {
                            let c = bdb.count_subtree_files(&fid).unwrap_or(0);
                            counts.insert(fid, c);
                        }
                        Ok((overlay, true, final_paths, counts))
                    })
                    .await?;
                overlay = ov_back;
                if !cas_ok {
                    (Vec::new(), 0usize, false)
                } else {
                    let mut orphan_count = 0usize;
                    let mut resolved =
                        Vec::with_capacity(staged_alive.len() + kept_deleted.len());
                    for (sc, new_path) in staged_alive.into_iter().zip(final_paths.into_iter()) {
                        if new_path.is_none() && sc.entry.node.is_some() {
                            orphan_count += 1;
                        }
                        resolved.push(ResolvedCloudChange {
                            file_id: sc.entry.file_id,
                            is_dir: sc.is_dir,
                            old_path: sc.old_path,
                            new_path,
                            old_parent_id: sc.old_parent_id,
                            old_name: sc.old_name,
                            old_md5: sc.old_md5,
                            old_size: sc.old_size,
                            new_node: sc.entry.node,
                            deleted_subtree_files: 0,
                        });
                    }
                    for sc in kept_deleted {
                        let deleted_subtree_files = if sc.is_dir {
                            deleted_subtree_counts
                                .get(&sc.entry.file_id)
                                .copied()
                                .unwrap_or(0)
                        } else {
                            0
                        };
                        resolved.push(ResolvedCloudChange {
                            file_id: sc.entry.file_id,
                            is_dir: sc.is_dir,
                            old_path: sc.old_path,
                            new_path: None,
                            old_parent_id: sc.old_parent_id,
                            old_name: sc.old_name,
                            old_md5: sc.old_md5,
                            old_size: sc.old_size,
                            new_node: None,
                            deleted_subtree_files,
                        });
                    }
                    (resolved, orphan_count, true)
                }
            };
            if !cas_ok_pass3 {
                continue;
            }

            let defer_token_advance = orphan_alive_count > 0;
            if orphan_alive_count > 0 && !dry_run {
                self.emit_log(
                    "WARN",
                    "TreeHealth",
                    format!(
                        "网盘 '{}' 增量更新在父链回查后仍有 {} 个无法解析的孤儿节点，已暂缓推进 start_page_token 防永久漏同步，建议执行一次「全量拉取目录树」校准",
                        drive.drive_name, orphan_alive_count
                    ),
                );
            }
            let mut rclone_hints: Vec<RcloneRefreshHint> = Vec::new();
            let mut alist_refresh_paths: Vec<(String, bool)> = Vec::new();
            for rc in &resolved_changes {
                // Skip pure permission/attribute touches (same path, unchanged MD5/size, or untouched dir)
                // so bulk permission storms never flood Rclone/Alist or trigger root recursive refreshes.
                if is_pure_attribute_touch(
                    rc.is_dir,
                    rc.old_path.as_deref(),
                    rc.new_path.as_deref(),
                    &rc.old_md5,
                    rc.old_size,
                    rc.new_node.as_ref(),
                ) {
                    continue;
                }
                if let Some(ref op) = rc.old_path {
                    rclone_hints.push(RcloneRefreshHint {
                        path: op.clone(),
                        is_dir: rc.is_dir,
                        is_deleted: true,
                    });
                    alist_refresh_paths.push((op.clone(), rc.is_dir));
                }
                if let Some(ref np) = rc.new_path {
                    rclone_hints.push(RcloneRefreshHint {
                        path: np.clone(),
                        is_dir: rc.is_dir,
                        is_deleted: false,
                    });
                    alist_refresh_paths.push((np.clone(), rc.is_dir));
                }
            }

            let need_sync_rclone = should_use_sync_rclone_barrier(&tasks, &cfg);
            let mut deferred_rclone_alist = false;
            if !dry_run && !rclone_hints.is_empty() {
                if need_sync_rclone {
                    // Run Rclone barrier wait + Alist refresh OUTSIDE `drive_locks` while ensuring
                    // Rclone barrier completes BEFORE local-mount tasks read from mount.
                    self.dispatch_rclone_and_alist_refresh(
                        &cfg,
                        &rclone_hints,
                        &alist_refresh_paths,
                        true,
                    )
                    .await;
                    // Verify cursor was not advanced by another sync before running local task apply.
                    let cur_token = self
                        .db
                        .get_drive(drive_id)
                        .await?
                        .map(|d| d.start_page_token)
                        .unwrap_or_default();
                    if cur_token != base_token {
                        continue;
                    }
                } else {
                    deferred_rclone_alist = true;
                }
            }

            // Acquire `strm_dir_locks` for ALL effective task STRM roots (including absolute
            // `folder_mappings[*].strm_sub_dir` overrides and overlapping parent/child subtrees)
            // atomically BEFORE pre-apply CAS check and hold them across `apply_changes_to_task_with_pool_snapshot`
            // AND Step 10's CAS-checked `drive_locks` commit (strict ordering: `drive_incremental_locks` -> `strm_dir_locks` -> `drive_locks`).
            // This prevents concurrent full syncs or `approve_pending_batch` from racing on local disk
            // while keeping `drive_locks` free during disk/metadata I/O.
            let task_strm_dirs: Vec<PathBuf> = tasks
                .iter()
                .flat_map(Self::collect_task_strm_roots)
                .collect();
            let _fs_guards = self
                .lock_for_strm_dirs_cancellable(&task_strm_dirs, parent_ctrl)
                .await?;

            // Verify cursor was not advanced by another sync (e.g. full-tree rebuild) AND
            // pre-snapshot all `overlay` sibling/moved-dir SQLite reads under `drive_locks` so
            // `apply_changes_to_task_with_pool_snapshot` performs zero unlocked `gd_nodes` reads.
            let apply_snapshot = {
                let _drive_guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                let drive_id_owned = drive_id.to_string();
                let base_token_owned = base_token.clone();
                let changes_for_snap = resolved_changes.clone();
                let ov_for_snap = overlay.clone();
                let snap_opt = self
                    .db
                    .run_blocking(move |bdb| {
                        let cur_token = bdb
                            .get_drive(&drive_id_owned)?
                            .map(|d| d.start_page_token)
                            .unwrap_or_default();
                        if cur_token != base_token_owned {
                            return Ok(None);
                        }
                        Ok(Some(Self::build_incremental_apply_snapshot(
                            &bdb,
                            &drive_id_owned,
                            &changes_for_snap,
                            &ov_for_snap,
                        )))
                    })
                    .await?;
                match snap_opt {
                    Some(snap) => snap,
                    None => {
                        drop(_drive_guard);
                        drop(_fs_guards);
                        continue;
                    }
                }
            };

            // Apply changes to tasks (disk I/O + metadata downloads/uploads) OUTSIDE `drive_locks`
            // while `_fs_guards` serializes local disk writers per `strm_output_dir` / mapping root.
            // All SQLite reads were pre-snapshotted above, and all SQLite mutations (`PendingApprovalBatch`
            // and uploaded metadata `CloudNode`s) are deferred until Step 10's CAS-checked `drive_locks` commit.
            let mut all_reports = Vec::new();
            let mut task_updates: Vec<(SyncTask, SyncExecutionStats)> = Vec::new();
            let mut pending_downstream: Vec<PendingTaskDownstream> = Vec::new();
            let mut pending_approval_batches: Vec<PendingApprovalBatch> = Vec::new();
            let mut uploaded_meta_nodes: Vec<CloudNode> = Vec::new();
            let mut cached_read_pool: Option<ResolvedReadPool> = None;
            for mut task in tasks.clone() {
                let (rep, pd, maybe_batch, mut up_nodes) = self
                    .apply_changes_to_task_with_pool_snapshot(
                        &task,
                        &acc,
                        &drive,
                        &resolved_changes,
                        &apply_snapshot,
                        &cfg,
                        trigger_source,
                        dry_run,
                        &mut cached_read_pool,
                    )
                    .await?;
                if let Some(pd) = pd {
                    pending_downstream.push(pd);
                }
                if let Some(batch) = maybe_batch {
                    pending_approval_batches.push(batch);
                }
                uploaded_meta_nodes.append(&mut up_nodes);
                let has_effective_activity = rep.strm_created > 0
                    || rep.strm_updated > 0
                    || rep.strm_deleted > 0
                    || rep.folders_fast_deleted > 0
                    || rep.meta_downloaded > 0
                    || rep.meta_uploaded > 0
                    || rep.meta_deleted_or_gc > 0
                    || rep.duplicate_siblings_spared > 0
                    || rep.wash_upgrades_refreshed > 0
                    || rep.circuit_breaker_triggered
                    || !rep.errors.is_empty();
                if !dry_run && has_effective_activity {
                    task.last_run_at = Some(Utc::now());
                    task.last_status = format!(
                        "{}: +{} / ~{} / -{} STRM",
                        trigger_source, rep.strm_created, rep.strm_updated, rep.strm_deleted
                    );
                    task_updates.push((task, rep.clone()));
                }
                all_reports.push(rep);
            }

            // Atomic single-transaction CAS-checked commit under short `drive_locks`:
            // verify `start_page_token == base_token`, then persist ALL staged node mutations
            // (including uploaded metadata nodes), `PendingApprovalBatch` rows, AND advance
            // `start_page_token` together ONLY AFTER every task succeeded.
            if !dry_run {
                let committed = {
                    let _drive_guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                    let cur_token = self
                        .db
                        .get_drive(drive_id)
                        .await?
                        .map(|d| d.start_page_token)
                        .unwrap_or_default();
                    if cur_token != base_token {
                        false
                    } else {
                        for up_node in uploaded_meta_nodes {
                            overlay.upsert(up_node);
                        }
                        let ordered_upserts = overlay.ordered_upserts();
                        let deleted_dir_ids = overlay.deleted_dir_ids;
                        let deleted_file_ids = overlay.deleted_file_ids;
                        let drive_id_owned = drive_id.to_string();
                        let token_opt = if defer_token_advance {
                            None
                        } else {
                            Some(new_token.clone())
                        };
                        let batches_to_save = pending_approval_batches;
                        let updates_to_save = task_updates;
                        let metrics_info: Vec<(bool, u128)> = updates_to_save
                            .iter()
                            .map(|(_, rep)| (!rep.errors.is_empty(), rep.duration_ms))
                            .collect();
                        self.db
                            .run_blocking_write(move |db| {
                                db.commit_incremental_batch(
                                    &drive_id_owned,
                                    &ordered_upserts,
                                    &deleted_dir_ids,
                                    &deleted_file_ids,
                                    token_opt.as_deref(),
                                )?;
                                for batch in &batches_to_save {
                                    db.save_pending_approval(batch)?;
                                }
                                for (task, rep) in &updates_to_save {
                                    let _ = db.upsert_task(task);
                                    let _ = db.append_history(rep);
                                }
                                Ok(())
                            })
                            .await?;
                        for (has_err, dur_ms) in metrics_info {
                            let outcome = if has_err { "error" } else { "success" };
                            crate::metrics::record_sync_run(
                                "incremental",
                                outcome,
                                dur_ms as f64 / 1000.0,
                            );
                        }
                        true
                    }
                };
                if !committed {
                    // Another sync or full-tree commit advanced the cursor during the unlocked window;
                    // drop `_fs_guards` and retry cleanly from the latest token without having
                    // persisted any stale overlay, uploaded nodes, or PendingApprovalBatch rows.
                    drop(_fs_guards);
                    continue;
                }
                if trigger_source != "WorkflowIncremental" {
                    let total_created: usize = all_reports.iter().map(|r| r.strm_created).sum();
                    let total_deleted: usize = all_reports.iter().map(|r| r.strm_deleted).sum();
                    let any_cb = all_reports.iter().any(|r| r.circuit_breaker_triggered);
                    crate::workflow::dispatch_internal_event(
                        self.clone(),
                        "drive_push_completed",
                        Some(drive_id.to_string()),
                        None,
                        serde_json::json!({
                            "drive_id": drive_id,
                            "drive_name": drive.drive_name,
                            "trigger_source": trigger_source,
                            "strm_created": total_created,
                            "strm_deleted": total_deleted,
                        }),
                    );
                    if any_cb {
                        crate::workflow::dispatch_internal_event(
                            self.clone(),
                            "circuit_breaker_triggered",
                            Some(drive_id.to_string()),
                            None,
                            serde_json::json!({
                                "drive_id": drive_id,
                                "drive_name": drive.drive_name,
                            }),
                        );
                    }
                }
            }

            // Release `_fs_guards` and `drive_incremental_locks` BEFORE deferred Rclone/Alist and downstream dispatch!
            drop(_fs_guards);
            drop(inc_guard.take());

            if deferred_rclone_alist {
                self.dispatch_rclone_and_alist_refresh(
                    &cfg,
                    &rclone_hints,
                    &alist_refresh_paths,
                    false,
                )
                .await;
            }

            if !pending_downstream.is_empty() {
                self.dispatch_pending_downstream(pending_downstream).await;
            }

            return Ok(all_reports);
        }

        drop(inc_guard.take());
        self.emit_log(
            "WARN",
            trigger_source,
            format!(
                "网盘 '{}' 增量同步因并发游标更新连续重试 {} 次仍未提交，本次暂缓退出，待下轮同步自动追平",
                initial_drive.drive_name, MAX_CAS_ATTEMPTS
            ),
        );
        Ok(Vec::new())
    }

    async fn dispatch_rclone_and_alist_refresh(
        &self,
        cfg: &AppConfig,
        rclone_hints: &[RcloneRefreshHint],
        alist_refresh_paths: &[(String, bool)],
        sync_barrier: bool,
    ) {
        let rclone_fut = async {
            let rc_logs = self
                .dispatcher
                .notify_rclone(
                    &cfg.rclone_shared_mappings,
                    &cfg.rclone_targets,
                    rclone_hints,
                    sync_barrier,
                )
                .await;
            let did_rclone = !rc_logs.is_empty();
            for msg in rc_logs {
                self.emit_log("INFO", "Rclone", msg);
            }
            if sync_barrier && did_rclone && cfg.server.rclone_wait_seconds > 0 {
                tokio::time::sleep(Duration::from_secs(
                    cfg.server.rclone_wait_seconds.min(120),
                ))
                .await;
            }
        };
        let alist_fut = async {
            for msg in self
                .dispatcher
                .notify_alist(&cfg.alist_targets, alist_refresh_paths)
                .await
            {
                self.emit_log("INFO", "Alist", msg);
            }
        };
        tokio::join!(rclone_fut, alist_fut);
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    async fn apply_changes_to_task(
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
    async fn apply_changes_to_task_with_pool(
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
    async fn apply_changes_to_task_with_pool_snapshot(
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
            let monitor_prefix =
                Self::normalize_monitor_prefix(&drive.drive_name, &m.cloud_path);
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
                            if let Some(descendants) = apply_snapshot.dir_subtrees.get(&ch.file_id) {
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
                                stats.sample_actions.push(format!(
                                    "[同名保护] 忽略删除 '{}'",
                                    o_rel
                                ));
                                continue;
                            }
                        }

                        let cloud_fp = format!(
                            "{}/{}",
                            monitor_prefix.trim_end_matches('/'),
                            o_rel
                        );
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
                                    .map_err(|e| anyhow!("统计待删目录 STRM 数量任务异常: {}", e))?;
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
                                        let sp_check = sp.clone();
                                        let exists = tokio::task::spawn_blocking(move || sp_check.exists())
                                            .await
                                            .map_err(|e| anyhow!("检查待删 STRM 状态任务异常: {}", e))?;
                                        if exists {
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
                                let meta_check = local_meta.clone();
                                let meta_exists =
                                    tokio::task::spawn_blocking(move || meta_check.exists())
                                        .await
                                        .map_err(|e| anyhow!("检查待删元数据状态任务异常: {}", e))?;
                                let dec = evaluate_alive_metadata(
                                    &scoped_task,
                                    false,
                                    meta_exists,
                                    false,
                                    0,
                                    0,
                                    true,
                                    false,
                                );
                                if dec == AliveMetaDecision::DeleteLocal && meta_exists {
                                    if !dry_run {
                                        let meta_to_rm = local_meta.clone();
                                        let _ = tokio::task::spawn_blocking(move || {
                                            std::fs::remove_file(&meta_to_rm)
                                        })
                                        .await;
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
                            let cloud_fp = format!(
                                "{}/{}",
                                monitor_prefix.trim_end_matches('/'),
                                o_rel
                            );
                            if ch.is_dir {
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
                                    stats.sample_actions.push(format!(
                                        "[同名保护] 改名/移走保留旧位 '{}'",
                                        o_rel
                                    ));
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
                                                let removed = tokio::task::spawn_blocking(move || {
                                                    if old_meta.exists() {
                                                        if !dry_run {
                                                            let _ = std::fs::remove_file(&old_meta);
                                                        }
                                                        true
                                                    } else {
                                                        false
                                                    }
                                                })
                                                .await
                                                .map_err(|e| anyhow!("清理迁移旧元数据任务异常: {}", e))?;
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
                                        tokio::task::spawn_blocking(move || local_meta.exists())
                                            .await
                                            .map_err(|e| anyhow!("检查本地元数据状态任务异常: {}", e))?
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
            let del_res = tokio::task::spawn_blocking(move || -> Result<(usize, usize, usize, Vec<String>, Vec<DownstreamChangeEvent>)> {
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
                let strm_path_bg = strm_path.clone();
                let force_overwrite = scoped_task.force_overwrite_strm;
                let write_outcome = tokio::task::spawn_blocking(move || {
                    write_strm_if_changed(&strm_path_bg, &link, force_overwrite, dry_run)
                })
                .await
                .map_err(|e| anyhow!("写入 STRM 文件任务异常: {}", e))??;
                match write_outcome {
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

        let pending_downstream = if !dry_run
            && (!downstream_events.is_empty() || !extra_broadcasts.is_empty())
        {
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
        if parent_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
            bail!("任务已取消");
        }
        let task_meta = self
            .db
            .get_task(task_id)
            .await?
            .ok_or_else(|| anyhow!("Task '{}' not found", task_id))?;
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

        self.run_task_full_sync_core(
            task_id,
            mode,
            refresh_cloud_tree_first,
            dry_run,
            duplicate_policy,
            None,
            false,
            Some(job_ctx),
        )
        .await
    }

    /// Kept for compatibility with unit tests.
    /// Acquires `drive_locks` only for SQLite/STRM mutations and dispatches downstream outside `drive_locks`.
    #[cfg(test)]
    async fn run_task_full_sync_locked(
        &self,
        task_id: &str,
        mode: SyncTriggerMode,
        refresh_cloud_tree_first: bool,
        dry_run: bool,
        duplicate_policy: DuplicateStrmPolicy,
        mode_override: Option<&str>,
        skip_empty_history: bool,
    ) -> Result<SyncExecutionStats> {
        self.run_task_full_sync_core(
            task_id,
            mode,
            refresh_cloud_tree_first,
            dry_run,
            duplicate_policy,
            mode_override,
            skip_empty_history,
            None,
        )
        .await
    }

    /// Full task sync orchestrator.
    /// Caller MUST NOT hold `drive_locks`.
    /// Runs mount checks, two-phase lockless tree refreshes, `PreTreeSyncCatchup`, Rclone barriers,
    /// and downstream Emby/webhook/broadcast dispatch OUTSIDE `drive_locks`, acquiring `drive_locks`
    /// ONLY for `run_task_full_sync_body_locked`.
    #[allow(clippy::too_many_arguments)]
    async fn run_task_full_sync_core(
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
        let task = self
            .db
            .get_task(task_id)
            .await?
            .ok_or_else(|| anyhow!("Task '{}' not found", task_id))?;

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
                .pull_drive_full_tree_two_phase(
                    &task.drive_id,
                    Some(&task_job_id),
                    false,
                    false,
                    false,
                )
                .await?
                .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;
            if !dry_run && outcome.window_change_count > 0 && !outcome.rclone_hints.is_empty() {
                let need_sync_rclone = task.strm_mode == StrmMode::Local
                    || task.meta_download_source == MetaDownloadSource::LocalMount;
                let rc_logs = self
                    .dispatcher
                    .notify_rclone(
                        &cfg.rclone_shared_mappings,
                        &cfg.rclone_targets,
                        &outcome.rclone_hints,
                        need_sync_rclone,
                    )
                    .await;
                let did_rclone = !rc_logs.is_empty();
                for msg in rc_logs {
                    self.emit_log("INFO", "Rclone", msg);
                }
                if did_rclone && need_sync_rclone && cfg.server.rclone_wait_seconds > 0 {
                    tokio::time::sleep(Duration::from_secs(
                        cfg.server.rclone_wait_seconds.min(120),
                    ))
                    .await;
                }
            }
        } else if mode == SyncTriggerMode::FullTree
            && !refresh_cloud_tree_first
            && !task.drive_id.is_empty()
            && mode_override != Some("TreeRebuildReconcile")
        {
            // Ensure local SQLite tree is fresh before reconciling!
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
                            .pull_drive_full_tree_two_phase(
                                &task.drive_id,
                                Some(&task_job_id),
                                false,
                                false,
                                false,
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
                            let _ = self
                                .pull_drive_full_tree_two_phase(
                                    &task.drive_id,
                                    Some(&task_job_id),
                                    false,
                                    false,
                                    false,
                                )
                                .await?
                                .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;
                        } else if es.contains("HTTP 400") || es.contains("HTTP 410") || es.contains("pageToken") {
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
                            let _ = self
                                .pull_drive_full_tree_two_phase(
                                    &task.drive_id,
                                    Some(&task_job_id),
                                    false,
                                    false,
                                    false,
                                )
                                .await?
                                .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;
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

        let (stats, pending_downstream) = self
            .run_task_full_sync_body_inner(
                task,
                cfg,
                mode,
                dry_run,
                duplicate_policy,
                mode_override,
                skip_empty_history,
                Some((task_job_id, task_ctrl)),
                pre_sync_tree_notice,
                false,
                None,
            )
            .await?;

        if let Some(pd) = pending_downstream {
            self.dispatch_pending_downstream(vec![pd]).await;
        }

        Ok(stats)
    }

    /// Caller MUST hold `self.lock_for_drive(&task.drive_id)` whenever `task.drive_id` is non-empty!
    /// Performs SQLite/local STRM/metadata reconciliation and returns any downstream notifications
    /// to be dispatched AFTER `drive_locks` is dropped.
    #[allow(clippy::too_many_arguments, dead_code)]
    async fn run_task_full_sync_body_locked(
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

    /// Core full sync body.
    /// When `drive_lock_held` is false:
    /// - Acquires `strm_dir_locks` for `task.strm_output_dir` BEFORE any `drive_locks` acquisition
    ///   and holds it across the snapshot read, local disk scan/writes, orphan cleanup, and short
    ///   SQLite commits (serializing local disk writers without blocking `drive_locks`).
    /// - Acquires `drive_locks` ONLY for:
    ///   1) a short initial SQLite snapshot read (drive, account, and subtree nodes — optionally
    ///      applying an in-memory `window_overlay` when `start_page_token` matches), and
    ///   2) short SQLite commits (uploaded nodes, pending approval batch, task status/history),
    ///   keeping `drive_locks` completely free during `FullLocal` disk scans, `FullTree`
    ///   reconciliation, pooled metadata transfers, and orphan cleanups.
    #[allow(clippy::too_many_arguments)]
    async fn run_task_full_sync_body_inner(
        &self,
        mut task: SyncTask,
        cfg: AppConfig,
        mode: SyncTriggerMode,
        dry_run: bool,
        duplicate_policy: DuplicateStrmPolicy,
        mode_override: Option<&str>,
        skip_empty_history: bool,
        existing_job: Option<(String, Arc<JobControl>)>,
        pre_sync_tree_notice: Option<String>,
        drive_lock_held: bool,
        window_overlay: Option<(&str, &StagedTreeOverlay)>,
    ) -> Result<(SyncExecutionStats, Option<PendingTaskDownstream>)> {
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

        let mut extra_broadcasts: Vec<PendingBroadcast> = Vec::new();
        let t0 = Instant::now();
        let mode_label = mode_override.unwrap_or(match mode {
            SyncTriggerMode::FullLocal => "full_local",
            _ => "full_tree",
        });
        let mut stats = SyncExecutionStats {
            task_id: task.id.clone(),
            task_name: task.name.clone(),
            mode: mode_label.to_string(),
            dry_run,
            ..Default::default()
        };
        if let Some(notice) = pre_sync_tree_notice {
            stats.sample_actions.push(notice);
        }

        self.update_job_progress(&task_job_id, "正在扫描目录树并对账 STRM...".to_string(), 0, None);
        let mut was_cancelled = false;
        if !skip_empty_history {
            self.emit_log(
                "INFO",
                "TaskSync",
                format!("任务 '{}' 开始执行「{}」...", task.name, friendly_action),
            );
        }
        let mut scanned_entries_total = 0usize;
        let mut last_progress_report = Instant::now();

        let base_strm_root = PathBuf::from(&task.strm_output_dir);
        let task_strm_roots = Self::collect_task_strm_roots(&task);
        // Acquire `strm_dir_locks` for ALL effective task STRM roots (including absolute
        // `folder_mappings[*].strm_sub_dir` overrides and overlapping parent/child subtrees)
        // BEFORE any `drive_locks` acquisition when `!drive_lock_held` (strict ordering:
        // `strm_dir_locks` -> `drive_locks`), with cooperative `JobControl` cancellation.
        let _fs_guard = if !drive_lock_held && !task_strm_roots.is_empty() {
            Some(
                self.lock_for_strm_dirs_cancellable(&task_strm_roots, Some(&task_ctrl))
                    .await?,
            )
        } else {
            None
        };
        if !dry_run {
            let base_to_create = base_strm_root.clone();
            tokio::task::spawn_blocking(move || std::fs::create_dir_all(&base_to_create))
                .await
                .map_err(|e| anyhow!("创建输出根目录任务异常: {}", e))??;
        }

        let strm_exts = parse_ext_set(&task.strm_exts);
        let meta_exts = parse_ext_set(&task.meta_exts);
        let upload_exts = parse_ext_set(&task.upload_meta_whitelist);
        let exclude_kws = parse_keywords(&task.exclude_keywords);
        let min_bytes = (task.min_video_size_mb as i64) * 1024 * 1024;
        let mappings = task.effective_mappings();

        let mut expected_strm_paths: HashSet<PathBuf> = HashSet::new();
        let mut expected_meta_paths: HashSet<PathBuf> = HashSet::new();
        let mut downstream_events: Vec<DownstreamChangeEvent> = Vec::new();
        // (mapping_strm_root, cloud_monitor_path)
        let mut scanned_roots: Vec<(PathBuf, String)> = Vec::new();

        // Phase 1 (short locked snapshot read): read drive, account, and (for FullTree) subtree snapshots,
        // then immediately release `drive_locks` before scanning disk or transferring metadata.
        let (maybe_drive, maybe_acc, mut preloaded_subtrees) = {
            let snap_lock = if !task.drive_id.is_empty() && !drive_lock_held {
                Some(self.lock_for_drive(&task.drive_id))
            } else {
                None
            };
            let _snap_guard = match snap_lock.as_deref() {
                Some(lock) => Some(lock_mutex_cancellable(lock, Some(&task_ctrl)).await?),
                None => None,
            };
            let did = task.drive_id.clone();
            let is_full_local = mode == SyncTriggerMode::FullLocal;
            let mappings_for_snap = mappings.clone();
            let window_overlay_owned = window_overlay.map(|(tok, ov)| (tok.to_string(), ov.clone()));
            self.db
                .run_blocking(move |db| {
                    let maybe_drive = if !did.is_empty() {
                        db.get_drive(&did)?
                    } else {
                        None
                    };
                    let maybe_acc = if let Some(ref d) = maybe_drive {
                        db.get_account(&d.account_id)?
                    } else {
                        None
                    };
                    let mut subtrees: Vec<Option<(String, Vec<(CloudNode, String)>)>> =
                        Vec::with_capacity(mappings_for_snap.len());
                    if !is_full_local {
                        let drive = maybe_drive
                            .as_ref()
                            .ok_or_else(|| anyhow!("该任务未绑定 Google 网盘"))?;
                        let _acc = maybe_acc
                            .as_ref()
                            .ok_or_else(|| anyhow!("该网盘绑定的 Google 账号不存在"))?;
                        if drive.total_nodes == 0 {
                            bail!(
                                "网盘 '{}' 本地尚未建立目录树，请先执行全量拉取目录树",
                                drive.drive_name
                            );
                        }
                        let active_overlay = window_overlay_owned.as_ref().and_then(|(exp_tok, ov)| {
                            if drive.start_page_token == *exp_tok {
                                Some(ov)
                            } else {
                                None
                            }
                        });
                        for m in &mappings_for_snap {
                            let root_folder_id = if !m.cloud_folder_id.trim().is_empty() {
                                m.cloud_folder_id.trim().to_string()
                            } else if let Some(ov) = active_overlay {
                                ov.find_folder_id_by_path(&db, &drive.drive_id, &m.cloud_path)?
                                    .ok_or_else(|| {
                                        anyhow!(
                                            "在网盘 '{}' 目录树中未找到路径 '{}'",
                                            drive.drive_name,
                                            m.cloud_path
                                        )
                                    })?
                            } else {
                                db.find_folder_id_by_path(&drive.drive_id, &m.cloud_path)?
                                    .ok_or_else(|| {
                                        anyhow!(
                                            "在网盘 '{}' 目录树中未找到路径 '{}'",
                                            drive.drive_name,
                                            m.cloud_path
                                        )
                                    })?
                            };
                            let subtree_items = if let Some(ov) = active_overlay {
                                ov.list_subtree_files_with_rel_path(
                                    &db,
                                    &drive.drive_id,
                                    &root_folder_id,
                                )?
                            } else {
                                db.list_subtree_files_with_rel_path(
                                    &drive.drive_id,
                                    &root_folder_id,
                                )?
                            };
                            subtrees.push(Some((root_folder_id, subtree_items)));
                        }
                    }
                    Ok((maybe_drive, maybe_acc, subtrees))
                })
                .await?
        };
        let drive_name_str = maybe_drive
            .as_ref()
            .map(|d| d.drive_name.as_str())
            .unwrap_or("");
        let mut cached_read_pool: Option<ResolvedReadPool> = None;

        for (m_idx, m) in mappings.iter().enumerate() {
            if task_ctrl.is_cancelled() {
                was_cancelled = true;
                break;
            }
            let m_strm_root = Self::resolve_mapping_strm_root(&base_strm_root, &m.strm_sub_dir);
            if !dry_run {
                let root_to_create = m_strm_root.clone();
                tokio::task::spawn_blocking(move || std::fs::create_dir_all(&root_to_create))
                    .await
                    .map_err(|e| anyhow!("创建输出目录任务异常: {}", e))??;
            }
            if !scanned_roots.iter().any(|(r, _)| r == &m_strm_root) {
                scanned_roots.push((m_strm_root.clone(), m.cloud_path.clone()));
            }

            let mut scoped_task = task.clone();
            scoped_task.local_mount_root =
                Self::resolve_mapping_mount_root(&task, drive_name_str, m);

            if mode == SyncTriggerMode::FullLocal {
                let mount_root_str = scoped_task.local_mount_root.trim().to_string();
                if mount_root_str.is_empty() {
                    bail!(
                        "本地扫描模式要求有效的挂载源目录，当前 '{}' 不存在",
                        scoped_task.local_mount_root
                    );
                }
                let mount_root = PathBuf::from(&mount_root_str);
                self.update_job_progress(
                    &task_job_id,
                    format!("正在扫描本地目录 {}...", mount_root.display()),
                    scanned_entries_total,
                    None,
                );

                struct FullLocalScanOutcome {
                    was_cancelled: bool,
                    scanned_entries_total: usize,
                    last_progress_report: Instant,
                    strm_created: usize,
                    strm_updated: usize,
                    meta_downloaded: usize,
                    sample_actions: Vec<String>,
                    errors: Vec<String>,
                    downstream_events: Vec<DownstreamChangeEvent>,
                    expected_strm_paths: HashSet<PathBuf>,
                    expected_meta_paths: HashSet<PathBuf>,
                }

                let coord_bg = self.clone();
                let ctrl_bg = task_ctrl.clone();
                let job_id_bg = task_job_id.clone();
                let task_name_bg = task.name.clone();
                let scoped_task_bg = scoped_task.clone();
                let m_strm_root_bg = m_strm_root.clone();
                let strm_exts_bg = strm_exts.clone();
                let meta_exts_bg = meta_exts.clone();
                let exclude_kws_bg = exclude_kws.clone();
                let mut cur_scanned = scanned_entries_total;
                let mut cur_last_report = last_progress_report;
                let base_strm_created = stats.strm_created;
                let sample_room = 40usize.saturating_sub(stats.sample_actions.len());

                let scan_res = tokio::task::spawn_blocking(move || -> Result<FullLocalScanOutcome> {
                    if !mount_root.exists() {
                        bail!(
                            "本地扫描模式要求有效的挂载源目录，当前 '{}' 不存在",
                            scoped_task_bg.local_mount_root
                        );
                    }
                    let mut local_cancelled = false;
                    let mut local_strm_created = 0usize;
                    let mut local_strm_updated = 0usize;
                    let mut local_meta_downloaded = 0usize;
                    let mut local_sample_actions: Vec<String> = Vec::new();
                    let mut local_errors: Vec<String> = Vec::new();
                    let mut local_downstream_events: Vec<DownstreamChangeEvent> = Vec::new();
                    let mut local_expected_strm_paths: HashSet<PathBuf> = HashSet::new();
                    let mut local_expected_meta_paths: HashSet<PathBuf> = HashSet::new();

                    for entry in WalkDir::new(&mount_root).into_iter().flatten() {
                        if ctrl_bg.is_cancelled() {
                            local_cancelled = true;
                            break;
                        }
                        cur_scanned += 1;
                        if cur_scanned % 250 == 0
                            || cur_last_report.elapsed() >= Duration::from_secs(3)
                        {
                            cur_last_report = Instant::now();
                            let phase_msg = format!(
                                "已扫描 {} 项（新建 {} STRM）",
                                cur_scanned,
                                base_strm_created + local_strm_created
                            );
                            coord_bg.update_job_progress(
                                &job_id_bg,
                                phase_msg.clone(),
                                cur_scanned,
                                None,
                            );
                            if !skip_empty_history {
                                coord_bg.emit_log(
                                    "INFO",
                                    "TaskSync",
                                    format!("任务 '{}' 本地扫描进度：{}", task_name_bg, phase_msg),
                                );
                            }
                        }
                        if !entry.file_type().is_file() {
                            continue;
                        }
                        let full_src = entry.path();
                        let Ok(rel_os) = full_src.strip_prefix(&mount_root) else {
                            continue;
                        };
                        let rel_path = rel_os.to_string_lossy().replace('\\', "/");
                        if is_excluded_by_keywords(&rel_path, &exclude_kws_bg)
                            || (scoped_task_bg.skip_bdmv_fragments
                                && is_bdmv_or_dvd_fragment(&rel_path))
                        {
                            continue;
                        }
                        let fname = entry.file_name().to_string_lossy();
                        let ext = file_ext_lower(&fname);
                        let fsize = entry.metadata().map(|md| md.len() as i64).unwrap_or(0);

                        if strm_exts_bg.contains(&ext) {
                            if fsize > 0 && fsize < min_bytes {
                                continue;
                            }
                            let sp = match target_strm_file_path(&m_strm_root_bg, &rel_path) {
                                Ok(p) => p,
                                Err(e) => {
                                    tracing::warn!(
                                        rel = %rel_path,
                                        error = %e,
                                        "Skipping unsafe STRM path in local full sync"
                                    );
                                    local_errors.push(format!("{}: {}", rel_path, e));
                                    continue;
                                }
                            };
                            local_expected_strm_paths.insert(sp.clone());
                            let link = build_strm_content(
                                &scoped_task_bg,
                                &full_src.to_string_lossy(),
                                &rel_path,
                            );
                            match write_strm_if_changed(
                                &sp,
                                &link,
                                scoped_task_bg.force_overwrite_strm,
                                dry_run,
                            )? {
                                StrmWriteOutcome::Created => {
                                    local_strm_created += 1;
                                    if local_sample_actions.len() < sample_room {
                                        local_sample_actions.push(format!("[+STRM] {}", rel_path));
                                    }
                                    local_downstream_events.push(DownstreamChangeEvent {
                                        action: "create".into(),
                                        media_kind: "strm".into(),
                                        is_dir: false,
                                        cloud_rel_path: rel_path,
                                        local_path: sp.to_string_lossy().to_string(),
                                        file_size: fsize,
                                    });
                                }
                                StrmWriteOutcome::Updated => local_strm_updated += 1,
                                StrmWriteOutcome::Unchanged => {}
                            }
                        } else if meta_exts_bg.contains(&ext) {
                            let dst_meta = match Self::join_rel(&m_strm_root_bg, &rel_path) {
                                Ok(p) => p,
                                Err(e) => {
                                    tracing::warn!(
                                        rel = %rel_path,
                                        error = %e,
                                        "Skipping unsafe metadata path in local full sync"
                                    );
                                    local_errors.push(format!("{}: {}", rel_path, e));
                                    continue;
                                }
                            };
                            local_expected_meta_paths.insert(dst_meta.clone());
                            let dst_exists = dst_meta.exists();
                            let same = dst_exists
                                && dst_meta.metadata().map(|md| md.len() as i64).unwrap_or(-1)
                                    == fsize;
                            let src_mtime = entry
                                .metadata()
                                .ok()
                                .and_then(|md| md.modified().ok())
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                .map(|d| d.as_secs() as i64)
                                .unwrap_or(0);
                            let dst_mtime = dst_meta
                                .metadata()
                                .and_then(|md| md.modified())
                                .ok()
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                .map(|d| d.as_secs() as i64)
                                .unwrap_or(0);

                            let dec = evaluate_alive_metadata(
                                &scoped_task_bg,
                                true,
                                dst_exists,
                                same,
                                src_mtime,
                                dst_mtime,
                                false,
                                false,
                            );
                            if matches!(
                                dec,
                                AliveMetaDecision::DownloadFromCloud
                                    | AliveMetaDecision::OverwriteLocalFromCloud
                            ) {
                                if !dry_run {
                                    if let Some(p) = dst_meta.parent() {
                                        std::fs::create_dir_all(p)?;
                                    }
                                    std::fs::copy(full_src, &dst_meta)?;
                                }
                                local_meta_downloaded += 1;
                            }
                        }
                    }

                    Ok(FullLocalScanOutcome {
                        was_cancelled: local_cancelled,
                        scanned_entries_total: cur_scanned,
                        last_progress_report: cur_last_report,
                        strm_created: local_strm_created,
                        strm_updated: local_strm_updated,
                        meta_downloaded: local_meta_downloaded,
                        sample_actions: local_sample_actions,
                        errors: local_errors,
                        downstream_events: local_downstream_events,
                        expected_strm_paths: local_expected_strm_paths,
                        expected_meta_paths: local_expected_meta_paths,
                    })
                })
                .await
                .map_err(|e| anyhow!("本地扫描任务异常: {}", e))??;

                was_cancelled = scan_res.was_cancelled;
                scanned_entries_total = scan_res.scanned_entries_total;
                last_progress_report = scan_res.last_progress_report;
                stats.strm_created += scan_res.strm_created;
                stats.strm_updated += scan_res.strm_updated;
                stats.meta_downloaded += scan_res.meta_downloaded;
                stats.sample_actions.extend(scan_res.sample_actions);
                stats.errors.extend(scan_res.errors);
                downstream_events.extend(scan_res.downstream_events);
                expected_strm_paths.extend(scan_res.expected_strm_paths);
                expected_meta_paths.extend(scan_res.expected_meta_paths);
            } else {
                let drive = maybe_drive
                    .as_ref()
                    .ok_or_else(|| anyhow!("该任务未绑定 Google 网盘"))?;
                let acc = maybe_acc
                    .as_ref()
                    .ok_or_else(|| anyhow!("该网盘绑定的 Google 账号不存在"))?;

                let (root_folder_id, subtree_items) = preloaded_subtrees
                    .get_mut(m_idx)
                    .and_then(|slot| slot.take())
                    .ok_or_else(|| anyhow!("目录树快照缺失"))?;
                let monitor_prefix =
                    Self::normalize_monitor_prefix(&drive.drive_name, &m.cloud_path);
                let subtree_total = subtree_items.len();
                self.update_job_progress(
                    &task_job_id,
                    format!("正在对账 {} 个目录树节点...", subtree_total),
                    0,
                    Some(subtree_total),
                );

                // Pre-index duplicate sibling directories and duplicate sibling files inside this subtree
                let mut parent_of: HashMap<String, String> = HashMap::with_capacity(subtree_total);
                let mut dir_groups: HashMap<(String, String), Vec<(String, String)>> = HashMap::new();
                let mut file_groups: HashMap<(String, String), Vec<(String, String)>> = HashMap::new();
                for (n, rp) in &subtree_items {
                    parent_of.insert(n.id.clone(), n.parent_id.clone());
                    let key = (
                        n.parent_id.clone(),
                        Database::sanitize_drive_segment(&n.name),
                    );
                    if n.is_dir {
                        dir_groups
                            .entry(key)
                            .or_default()
                            .push((n.id.clone(), rp.clone()));
                    } else {
                        file_groups
                            .entry(key)
                            .or_default()
                            .push((n.id.clone(), rp.clone()));
                    }
                }
                let mut dup_dir_by_id: HashMap<String, (String, usize)> = HashMap::new();
                for entries in dir_groups.values() {
                    if entries.len() > 1 {
                        let cnt = entries.len();
                        for (id, rp) in entries {
                            dup_dir_by_id.insert(id.clone(), (rp.clone(), cnt));
                        }
                    }
                }
                let mut dup_file_by_id: HashMap<String, (String, usize)> = HashMap::new();
                for entries in file_groups.values() {
                    if entries.len() > 1 {
                        let cnt = entries.len();
                        for (id, rp) in entries {
                            dup_file_by_id.insert(id.clone(), (rp.clone(), cnt));
                        }
                    }
                }

                struct PendingMetaUp {
                    drive_id: String,
                    parent_id: String,
                    existing_file_id: Option<String>,
                    file_name: String,
                    src: PathBuf,
                }
                struct FullTreeReconcileOutcome {
                    was_cancelled: bool,
                    strm_created: usize,
                    strm_updated: usize,
                    meta_downloaded: usize,
                    meta_uploaded: usize,
                    duplicate_conflicts_skipped: usize,
                    duplicate_conflicts: Vec<DuplicateStrmConflict>,
                    sample_actions: Vec<String>,
                    errors: Vec<String>,
                    downstream_events: Vec<DownstreamChangeEvent>,
                    expected_strm_paths: HashSet<PathBuf>,
                    expected_meta_paths: HashSet<PathBuf>,
                    pending_meta_dls: Vec<PendingMetaDl>,
                    pending_meta_ups: Vec<PendingMetaUp>,
                }

                let coord_bg = self.clone();
                let ctrl_bg = task_ctrl.clone();
                let job_id_bg = task_job_id.clone();
                let scoped_task_bg = scoped_task.clone();
                let m_strm_root_bg = m_strm_root.clone();
                let strm_exts_bg = strm_exts.clone();
                let meta_exts_bg = meta_exts.clone();
                let upload_exts_bg = upload_exts.clone();
                let exclude_kws_bg = exclude_kws.clone();
                let base_strm_created = stats.strm_created;
                let sample_room = 40usize.saturating_sub(stats.sample_actions.len());
                let conflict_room = 200usize.saturating_sub(stats.duplicate_conflicts.len());
                let mut exp_strms_bg = std::mem::take(&mut expected_strm_paths);
                let mut exp_metas_bg = std::mem::take(&mut expected_meta_paths);

                let reconcile = tokio::task::spawn_blocking(move || -> Result<FullTreeReconcileOutcome> {
                    let mut local_cancelled = false;
                    let mut local_strm_created = 0usize;
                    let mut local_strm_updated = 0usize;
                    let mut local_meta_downloaded = 0usize;
                    let mut local_meta_uploaded = 0usize;
                    let mut local_dup_skipped = 0usize;
                    let mut local_dup_conflicts: Vec<DuplicateStrmConflict> = Vec::new();
                    let mut local_sample_actions: Vec<String> = Vec::new();
                    let mut local_errors: Vec<String> = Vec::new();
                    let mut local_downstream_events: Vec<DownstreamChangeEvent> = Vec::new();
                    let mut pending_meta_dls: Vec<PendingMetaDl> = Vec::new();
                    let mut pending_meta_ups: Vec<PendingMetaUp> = Vec::new();

                    for (idx, (node, rel_path)) in subtree_items.into_iter().enumerate() {
                        if ctrl_bg.is_cancelled() {
                            local_cancelled = true;
                            break;
                        }
                        if (idx + 1) % 300 == 0 {
                            coord_bg.update_job_progress(
                                &job_id_bg,
                                format!(
                                    "已对账 {}/{} 个节点（新建 {} STRM）",
                                    idx + 1,
                                    subtree_total,
                                    base_strm_created + local_strm_created
                                ),
                                idx + 1,
                                Some(subtree_total),
                            );
                        }
                        if node.is_dir {
                            continue;
                        }
                        if is_excluded_by_keywords(&rel_path, &exclude_kws_bg)
                            || (scoped_task_bg.skip_bdmv_fragments
                                && is_bdmv_or_dvd_fragment(&rel_path))
                        {
                            continue;
                        }
                        let full_cp =
                            format!("{}/{}", monitor_prefix.trim_end_matches('/'), rel_path);
                        let ext = file_ext_lower(&node.name);
                        if strm_exts_bg.contains(&ext) {
                            if node.size > 0 && node.size < min_bytes {
                                continue;
                            }
                            let sp = match target_strm_file_path(&m_strm_root_bg, &rel_path) {
                                Ok(p) => p,
                                Err(e) => {
                                    tracing::warn!(
                                        rel = %rel_path,
                                        error = %e,
                                        "Skipping unsafe STRM path in cloud full sync"
                                    );
                                    local_errors.push(format!("{}: {}", rel_path, e));
                                    continue;
                                }
                            };
                            let is_first_for_sp = exp_strms_bg.insert(sp.clone());
                            if !is_first_for_sp {
                                continue;
                            }

                            // Detect duplicate ancestor folder or duplicate sibling file
                            let mut dup_reason: Option<(&'static str, String, usize)> = None;
                            let mut cur_parent = node.parent_id.as_str();
                            let mut hop_guard = 0usize;
                            while !cur_parent.is_empty()
                                && cur_parent != root_folder_id
                                && hop_guard < 64
                            {
                                hop_guard += 1;
                                if let Some((dir_rel, cnt)) = dup_dir_by_id.get(cur_parent) {
                                    // Keep walking up so outermost duplicate folder is reported
                                    dup_reason = Some(("duplicate_dir", dir_rel.clone(), *cnt));
                                }
                                match parent_of.get(cur_parent) {
                                    Some(next_p) => cur_parent = next_p.as_str(),
                                    None => break,
                                }
                            }
                            if dup_reason.is_none() {
                                if let Some((file_rel, cnt)) = dup_file_by_id.get(&node.id) {
                                    dup_reason = Some(("duplicate_file", file_rel.clone(), *cnt));
                                }
                            }

                            if let Some((kind, target, count)) = dup_reason {
                                if !sp.exists() {
                                    let skipped = duplicate_policy == DuplicateStrmPolicy::Skip;
                                    if local_dup_conflicts.len() < conflict_room {
                                        local_dup_conflicts.push(DuplicateStrmConflict {
                                            rel_path: rel_path.clone(),
                                            conflict_kind: kind.to_string(),
                                            conflict_target: target,
                                            duplicate_count: count,
                                            skipped,
                                        });
                                    }
                                    if skipped {
                                        local_dup_skipped += 1;
                                        if local_sample_actions.len() < sample_room {
                                            local_sample_actions
                                                .push(format!("[跳过重名冲突] {}", rel_path));
                                        }
                                        continue;
                                    }
                                }
                            }

                            let link = build_strm_content(&scoped_task_bg, &full_cp, &rel_path);
                            match write_strm_if_changed(
                                &sp,
                                &link,
                                scoped_task_bg.force_overwrite_strm,
                                dry_run,
                            )? {
                                StrmWriteOutcome::Created => {
                                    local_strm_created += 1;
                                    if local_sample_actions.len() < sample_room {
                                        local_sample_actions.push(format!("[+STRM] {}", rel_path));
                                    }
                                    local_downstream_events.push(DownstreamChangeEvent {
                                        action: "create".into(),
                                        media_kind: "strm".into(),
                                        is_dir: false,
                                        cloud_rel_path: full_cp,
                                        local_path: sp.to_string_lossy().to_string(),
                                        file_size: node.size,
                                    });
                                }
                                StrmWriteOutcome::Updated => local_strm_updated += 1,
                                StrmWriteOutcome::Unchanged => {}
                            }
                        } else if meta_exts_bg.contains(&ext) {
                            let dst_meta = match Self::join_rel(&m_strm_root_bg, &rel_path) {
                                Ok(p) => p,
                                Err(e) => {
                                    tracing::warn!(
                                        rel = %rel_path,
                                        error = %e,
                                        "Skipping unsafe metadata path in cloud full sync"
                                    );
                                    local_errors.push(format!("{}: {}", rel_path, e));
                                    continue;
                                }
                            };
                            let is_first_for_meta = exp_metas_bg.insert(dst_meta.clone());
                            if !is_first_for_meta {
                                continue;
                            }

                            let local_exists = dst_meta.exists();
                            let same_content = if local_exists {
                                if !node.md5_checksum.is_empty() {
                                    compute_file_md5(&dst_meta)
                                        .map(|m| m.eq_ignore_ascii_case(&node.md5_checksum))
                                        .unwrap_or(false)
                                } else {
                                    dst_meta.metadata().map(|md| md.len() as i64).unwrap_or(-1)
                                        == node.size
                                }
                            } else {
                                false
                            };
                            let local_mtime = dst_meta
                                .metadata()
                                .and_then(|md| md.modified())
                                .ok()
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                .map(|d| d.as_secs() as i64)
                                .unwrap_or(0);
                            let can_upload = upload_exts_bg.contains(&ext)
                                && !is_stream_tech_cache(&node.name);
                            let dec = evaluate_alive_metadata(
                                &scoped_task_bg,
                                true,
                                local_exists,
                                same_content,
                                node.modified_time,
                                local_mtime,
                                false,
                                can_upload,
                            );
                            match dec {
                                AliveMetaDecision::DownloadFromCloud
                                | AliveMetaDecision::OverwriteLocalFromCloud => {
                                    if dry_run {
                                        local_meta_downloaded += 1;
                                        if local_sample_actions.len() < sample_room {
                                            local_sample_actions
                                                .push(format!("[+元数据] {}", rel_path));
                                        }
                                    } else {
                                        let use_local_mount = scoped_task_bg.meta_download_source
                                            == MetaDownloadSource::LocalMount
                                            && !scoped_task_bg.local_mount_root.trim().is_empty();
                                        pending_meta_dls.push(PendingMetaDl {
                                            node,
                                            full_cp,
                                            rel_path,
                                            dst: dst_meta,
                                            local_mount_root: scoped_task_bg
                                                .local_mount_root
                                                .clone(),
                                            use_local_mount,
                                            is_overwrite: dec
                                                == AliveMetaDecision::OverwriteLocalFromCloud,
                                        });
                                    }
                                }
                                AliveMetaDecision::UploadOverwriteToCloud => {
                                    if dry_run {
                                        local_meta_uploaded += 1;
                                    } else {
                                        pending_meta_ups.push(PendingMetaUp {
                                            drive_id: node.drive_id.clone(),
                                            parent_id: node.parent_id.clone(),
                                            existing_file_id: Some(node.id.clone()),
                                            file_name: node.name.clone(),
                                            src: dst_meta,
                                        });
                                    }
                                }
                                _ => {}
                            }
                        }
                    }

                    Ok(FullTreeReconcileOutcome {
                        was_cancelled: local_cancelled,
                        strm_created: local_strm_created,
                        strm_updated: local_strm_updated,
                        meta_downloaded: local_meta_downloaded,
                        meta_uploaded: local_meta_uploaded,
                        duplicate_conflicts_skipped: local_dup_skipped,
                        duplicate_conflicts: local_dup_conflicts,
                        sample_actions: local_sample_actions,
                        errors: local_errors,
                        downstream_events: local_downstream_events,
                        expected_strm_paths: exp_strms_bg,
                        expected_meta_paths: exp_metas_bg,
                        pending_meta_dls,
                        pending_meta_ups,
                    })
                })
                .await
                .map_err(|e| anyhow!("目录树对账任务异常: {}", e))??;

                was_cancelled = reconcile.was_cancelled;
                stats.strm_created += reconcile.strm_created;
                stats.strm_updated += reconcile.strm_updated;
                stats.meta_downloaded += reconcile.meta_downloaded;
                stats.meta_uploaded += reconcile.meta_uploaded;
                stats.duplicate_conflicts_skipped += reconcile.duplicate_conflicts_skipped;
                stats.duplicate_conflicts.extend(reconcile.duplicate_conflicts);
                stats.sample_actions.extend(reconcile.sample_actions);
                stats.errors.extend(reconcile.errors);
                downstream_events.extend(reconcile.downstream_events);
                expected_strm_paths = reconcile.expected_strm_paths;
                expected_meta_paths = reconcile.expected_meta_paths;
                let pending_meta_dls = reconcile.pending_meta_dls;
                let pending_meta_ups = reconcile.pending_meta_ups;

                // Concurrent SA-pooled metadata downloads for this mapping (auto-adaptive + 429 dynamic backoff)
                if !was_cancelled && !pending_meta_dls.is_empty() {
                    if cached_read_pool.is_none() {
                        cached_read_pool =
                            Some(self.resolve_drive_read_pool_cached(drive, acc).await);
                    }
                    let read_pool = cached_read_pool.as_ref().expect("cached read pool");
                    let dl_outcome = self
                        .run_concurrent_meta_downloads(
                            pending_meta_dls,
                            &drive.drive_id,
                            read_pool,
                            scoped_task.num_threads,
                            scoped_task.meta_download_cap,
                            Some(&task_job_id),
                            Some(&task_ctrl),
                        )
                        .await;
                    was_cancelled = dl_outcome.was_cancelled;
                    stats.meta_downloaded += dl_outcome.downloaded;
                    stats.errors.extend(dl_outcome.errors);
                    downstream_events.extend(dl_outcome.events.into_iter().flatten());
                }

                // Gentle concurrent metadata overwrite uploads using writable accounts
                if !was_cancelled && !pending_meta_ups.is_empty() {
                    let (w_accts, w_pkey, w_strat, w_cd) =
                        self.resolve_drive_write_pool(drive, acc, None, false).await;
                    if w_accts.is_empty() {
                        stats.errors.push(
                            "元数据回传跳过：当前网盘没有可用的可写账号（均开启只读锁或仅为查看者）"
                                .to_string(),
                        );
                    } else {
                        let up_conc = Self::resolve_meta_upload_streams(
                            scoped_task.meta_upload_streams,
                            w_accts.len(),
                            scoped_task.meta_upload_cap,
                            pending_meta_ups.len(),
                        );
                        let sem = Arc::new(Semaphore::new(up_conc));
                        let w_accts = Arc::new(w_accts);
                        let mut handles = Vec::with_capacity(pending_meta_ups.len());
                        for up in pending_meta_ups {
                            let permit = sem.clone().acquire_owned().await?;
                            if task_ctrl.wait_if_paused_or_cancelled().await {
                                was_cancelled = true;
                                drop(permit);
                                break;
                            }
                            let hub = self.gdrive.clone();
                            let db = self.db.clone();
                            let accts = w_accts.clone();
                            let pkey = w_pkey.clone();
                            handles.push(tokio::spawn(async move {
                                let _permit = permit;
                                let src_path = up.src.clone();
                                let bytes = match tokio::task::spawn_blocking(move || {
                                    std::fs::read(&src_path)
                                })
                                .await
                                {
                                    Ok(Ok(b)) => b,
                                    Ok(Err(e)) => return Err(e.to_string()),
                                    Err(e) => return Err(format!("读取元数据文件任务异常: {}", e)),
                                };
                                match hub
                                    .upload_metadata_file_pooled(
                                        &accts,
                                        &pkey,
                                        w_strat,
                                        w_cd,
                                        &up.drive_id,
                                        &up.parent_id,
                                        up.existing_file_id.as_deref(),
                                        &up.file_name,
                                        &bytes,
                                    )
                                    .await
                                {
                                    Ok(up_node) => {
                                        let id_for_rec = up_node.id.clone();
                                        let md5_for_rec = up_node.md5_checksum.clone();
                                        let _ = db
                                            .run_blocking_write(move |db| {
                                                db.record_self_upload(&id_for_rec, &md5_for_rec)
                                            })
                                            .await;
                                        Ok(up_node)
                                    }
                                    Err(e) => Err(e.to_string()),
                                }
                            }));
                        }
                        let mut uploaded_nodes = Vec::new();
                        for h in handles {
                            if let Ok(res) = h.await {
                                match res {
                                    Ok(up_node) => {
                                        stats.meta_uploaded += 1;
                                        uploaded_nodes.push(up_node);
                                    }
                                    Err(e) => stats.errors.push(e),
                                }
                            }
                        }
                        if !uploaded_nodes.is_empty() {
                            let _commit_guard = if !task.drive_id.is_empty() && !drive_lock_held {
                                let lock = self.lock_for_drive(&task.drive_id);
                                Some(lock_mutex_owned_cancellable(lock, Some(&task_ctrl)).await?)
                            } else {
                                None
                            };
                            let _ = self
                                .db
                                .run_blocking_write(move |db| {
                                    for n in &uploaded_nodes {
                                        let _ = db.upsert_node(n);
                                    }
                                    Ok(())
                                })
                                .await;
                        }
                    }
                }
            }
        }

        // Orphan STRM & local-only metadata scan ONLY inside mapped target roots.
        // CRITICAL: Never run orphan cleanup if the user cancelled midway, otherwise un-scanned
        // existing STRMs would be falsely treated as orphans and deleted!
        let mut stale_strms: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut local_only_metas: Vec<(PathBuf, String, String, String)> = Vec::new();

        if was_cancelled {
            stats
                .sample_actions
                .push("[已手动停止] 已跳过孤儿清理阶段，本次已生成的 STRM 已保留".into());
            self.emit_log(
                "WARN",
                "TaskSync",
                format!(
                    "任务 '{}' 已手动停止，安全跳过孤儿清理（本次已新建 {} STRM）",
                    task.name, stats.strm_created
                ),
            );
        } else {
            let roots_bg = scanned_roots.clone();
            let exp_strms_bg = expected_strm_paths.clone();
            let exp_metas_bg = expected_meta_paths.clone();
            let meta_exts_bg = meta_exts.clone();
            let ctrl_bg = task_ctrl.clone();
            let (found_stale, found_local_metas, orphan_cancelled) =
                tokio::task::spawn_blocking(move || {
                    let mut stale: Vec<(PathBuf, PathBuf)> = Vec::new();
                    let mut local_metas: Vec<(PathBuf, String, String, String)> = Vec::new();
                    let mut cancelled = false;
                    for (m_strm_root, m_cloud_path) in &roots_bg {
                        if ctrl_bg.is_cancelled() {
                            cancelled = true;
                            break;
                        }
                        if !m_strm_root.exists() {
                            continue;
                        }
                        for entry in WalkDir::new(m_strm_root).into_iter().flatten() {
                            if ctrl_bg.is_cancelled() {
                                cancelled = true;
                                break;
                            }
                            if !entry.file_type().is_file() {
                                continue;
                            }
                            let p = entry.path().to_path_buf();
                            let fname = entry.file_name().to_string_lossy();
                            let ext = file_ext_lower(&fname);
                            if ext == ".strm" {
                                if !exp_strms_bg.contains(&p) {
                                    stale.push((p, m_strm_root.clone()));
                                }
                            } else if meta_exts_bg.contains(&ext) && !exp_metas_bg.contains(&p) {
                                if let Ok(rel_os) = p.strip_prefix(m_strm_root) {
                                    let rel_s = rel_os.to_string_lossy().replace('\\', "/");
                                    local_metas.push((p, rel_s, ext, m_cloud_path.clone()));
                                }
                            }
                        }
                        if cancelled {
                            break;
                        }
                    }
                    (stale, local_metas, cancelled)
                })
                .await
                .map_err(|e| anyhow!("孤儿扫描任务异常: {}", e))?;

            if orphan_cancelled {
                was_cancelled = true;
                stats
                    .sample_actions
                    .push("[已手动停止] 已跳过孤儿清理阶段，本次已生成的 STRM 已保留".into());
                self.emit_log(
                    "WARN",
                    "TaskSync",
                    format!(
                        "任务 '{}' 已手动停止，安全跳过孤儿清理（本次已新建 {} STRM）",
                        task.name, stats.strm_created
                    ),
                );
            } else {
                stale_strms = found_stale;
                local_only_metas = found_local_metas;
            }
        }

        let total_existing = expected_strm_paths.len() + stale_strms.len();
        if let Some(reason) = if dry_run || was_cancelled {
            None
        } else {
            Self::should_trigger_circuit_breaker(
                task.circuit_breaker_enabled,
                task.max_delete_count,
                task.max_delete_ratio,
                stale_strms.len(),
                stats.strm_created,
                total_existing,
            )
        } {
            let batch = PendingApprovalBatch {
                id: Uuid::new_v4().to_string(),
                task_id: task.id.clone(),
                task_name: task.name.clone(),
                created_at: Utc::now(),
                reason,
                delete_strm_paths: stale_strms
                    .iter()
                    .map(|(p, _)| p.to_string_lossy().to_string())
                    .collect(),
                delete_folder_paths: Vec::new(),
            };
            if !task.drive_id.is_empty() && !drive_lock_held {
                let lock = self.lock_for_drive(&task.drive_id);
                let _guard = lock_mutex_cancellable(&lock, Some(&task_ctrl)).await?;
                self.db.save_pending_approval(&batch).await?;
            } else {
                self.db.save_pending_approval(&batch).await?;
            }
            stats.circuit_breaker_triggered = true;
            stats.pending_approval_id = Some(batch.id);
            self.emit_log("WARN", "DeleteGuard", &batch.reason);
            extra_broadcasts.push(PendingBroadcast {
                event_kind: "circuit_breaker".into(),
                title: "StrmFlow 全量同步删除阈值告警".into(),
                body: batch.reason.clone(),
            });
        } else if !stale_strms.is_empty() {
            let stale_bg = stale_strms;
            let enable_gc = task.enable_paired_orphan_gc;
            let protect_subs = task.protect_subtitles_on_delete;
            let clean_empty = task.clean_empty_folders;
            let sample_room = 40usize.saturating_sub(stats.sample_actions.len());
            let (deleted_cnt, gc_cnt, sample_actions, del_events) =
                tokio::task::spawn_blocking(move || {
                    let mut del_cnt = 0usize;
                    let mut gc_total = 0usize;
                    let mut samples: Vec<String> = Vec::new();
                    let mut events: Vec<DownstreamChangeEvent> = Vec::with_capacity(stale_bg.len());
                    let mut gc_batches_by_root: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
                    for (sp, m_strm_root) in &stale_bg {
                        if !dry_run {
                            let _ = std::fs::remove_file(sp);
                        }
                        del_cnt += 1;
                        if samples.len() < sample_room {
                            samples.push(format!("[-失效STRM] {}", sp.display()));
                        }
                        events.push(DownstreamChangeEvent {
                            action: "delete".into(),
                            media_kind: "strm".into(),
                            is_dir: false,
                            cloud_rel_path: String::new(),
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
                    for (m_strm_root, batch_paths) in gc_batches_by_root {
                        if let Ok(gc_list) = gc_after_strms_deleted_batch(
                            &m_strm_root,
                            &batch_paths,
                            protect_subs,
                            clean_empty,
                            dry_run,
                        ) {
                            gc_total += gc_list.len();
                        }
                    }
                    (del_cnt, gc_total, samples, events)
                })
                .await
                .map_err(|e| anyhow!("清理失效 STRM 任务异常: {}", e))?;
            stats.strm_deleted += deleted_cnt;
            stats.meta_deleted_or_gc += gc_cnt;
            stats.sample_actions.extend(sample_actions);
            downstream_events.extend(del_events);
        }

        struct PendingLocalUpload {
            lp: PathBuf,
            rel_s: String,
            parent_fid: String,
            fname: String,
        }
        let mut pending_local_uploads: Vec<PendingLocalUpload> = Vec::new();
        let mut local_metas_to_delete: Vec<(PathBuf, String)> = Vec::new();

        let existing_local_only_metas = if local_only_metas.is_empty() {
            Vec::new()
        } else {
            tokio::task::spawn_blocking(move || {
                local_only_metas
                    .into_iter()
                    .filter(|(lp, _, _, _)| lp.exists())
                    .collect::<Vec<_>>()
            })
            .await
            .map_err(|e| anyhow!("检查本地多余元数据状态任务异常: {}", e))?
        };

        for (lp, rel_s, ext, m_cloud_path) in existing_local_only_metas {
            let can_upload = upload_exts.contains(&ext) && !is_stream_tech_cache(&rel_s);
            let dec =
                evaluate_alive_metadata(&task, false, true, false, 0, 0, false, can_upload);
            match dec {
                AliveMetaDecision::DeleteLocal => {
                    local_metas_to_delete.push((lp, rel_s));
                }
                AliveMetaDecision::UploadNewToCloud => {
                    if let (Some(ref drive), Some(_)) = (&maybe_drive, &maybe_acc) {
                        let parent_rel = Path::new(&rel_s)
                            .parent()
                            .map(|p| p.to_string_lossy().replace('\\', "/"))
                            .unwrap_or_default();
                        let full_parent_cp = if parent_rel.is_empty() {
                            m_cloud_path.clone()
                        } else {
                            format!("{}/{}", m_cloud_path.trim_end_matches('/'), parent_rel)
                        };
                        if let Ok(Some(parent_fid)) = self
                            .db
                            .find_folder_id_by_path(&drive.drive_id, &full_parent_cp)
                            .await
                        {
                            if dry_run {
                                stats.meta_uploaded += 1;
                                if stats.sample_actions.len() < 40 {
                                    stats.sample_actions.push(format!("[拟上传] {}", rel_s));
                                }
                            } else {
                                let fname = lp
                                    .file_name()
                                    .map(|n| n.to_string_lossy().to_string())
                                    .unwrap_or_default();
                                pending_local_uploads.push(PendingLocalUpload {
                                    lp,
                                    rel_s,
                                    parent_fid,
                                    fname,
                                });
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        if !local_metas_to_delete.is_empty() {
            let sample_room = 40usize.saturating_sub(stats.sample_actions.len());
            let (deleted_cnt, samples) = tokio::task::spawn_blocking(move || {
                let mut cnt = 0usize;
                let mut samples = Vec::new();
                for (lp, rel_s) in local_metas_to_delete {
                    if !dry_run {
                        let _ = std::fs::remove_file(&lp);
                    }
                    cnt += 1;
                    if samples.len() < sample_room {
                        samples.push(format!("[-多余元数据] {}", rel_s));
                    }
                }
                (cnt, samples)
            })
            .await
            .map_err(|e| anyhow!("清理多余元数据任务异常: {}", e))?;
            stats.meta_deleted_or_gc += deleted_cnt;
            stats.sample_actions.extend(samples);
        }

        if !was_cancelled && !pending_local_uploads.is_empty() {
            if let (Some(ref drive), Some(ref acc)) = (&maybe_drive, &maybe_acc) {
                let (w_accts, w_pkey, w_strat, w_cd) =
                    self.resolve_drive_write_pool(drive, acc, None, false).await;
                if w_accts.is_empty() {
                    stats.errors.push(
                        "本地新增元数据回传跳过：当前网盘没有可用的可写账号（均开启只读锁或仅为查看者）"
                            .to_string(),
                    );
                } else {
                    let up_conc = Self::resolve_meta_upload_streams(
                        task.meta_upload_streams,
                        w_accts.len(),
                        task.meta_upload_cap,
                        pending_local_uploads.len(),
                    );
                    let sem = Arc::new(Semaphore::new(up_conc));
                    let w_accts = Arc::new(w_accts);
                    let mut handles = Vec::with_capacity(pending_local_uploads.len());
                    for item in pending_local_uploads {
                        let permit = sem.clone().acquire_owned().await?;
                        if task_ctrl.wait_if_paused_or_cancelled().await {
                            drop(permit);
                            break;
                        }
                        let hub = self.gdrive.clone();
                        let db = self.db.clone();
                        let accts = w_accts.clone();
                        let pkey = w_pkey.clone();
                        let did = drive.drive_id.clone();
                        handles.push(tokio::spawn(async move {
                            let _permit = permit;
                            let lp_bg = item.lp.clone();
                            let bytes = match tokio::task::spawn_blocking(move || {
                                std::fs::read(&lp_bg)
                            })
                            .await
                            {
                                Ok(Ok(b)) => b,
                                Ok(Err(e)) => return (item.rel_s, Err(e.to_string())),
                                Err(e) => {
                                    return (item.rel_s, Err(format!("读取本地元数据任务异常: {}", e)));
                                }
                            };
                            match hub
                                .upload_metadata_file_pooled(
                                    &accts,
                                    &pkey,
                                    w_strat,
                                    w_cd,
                                    &did,
                                    &item.parent_fid,
                                    None,
                                    &item.fname,
                                    &bytes,
                                )
                                .await
                            {
                                Ok(uploaded_node) => {
                                    let id_for_rec = uploaded_node.id.clone();
                                    let md5_for_rec = uploaded_node.md5_checksum.clone();
                                    let _ = db
                                        .run_blocking_write(move |db| {
                                            db.record_self_upload(&id_for_rec, &md5_for_rec)
                                        })
                                        .await;
                                    (item.rel_s, Ok(uploaded_node))
                                }
                                Err(e) => (item.rel_s, Err(e.to_string())),
                            }
                        }));
                    }
                    let mut uploaded_nodes = Vec::new();
                    for h in handles {
                        if let Ok((rel_s, res)) = h.await {
                            match res {
                                Ok(uploaded_node) => {
                                    stats.meta_uploaded += 1;
                                    if stats.sample_actions.len() < 40 {
                                        stats.sample_actions.push(format!("[上传元数据] {}", rel_s));
                                    }
                                    uploaded_nodes.push(uploaded_node);
                                }
                                Err(e) => stats.errors.push(e),
                            }
                        }
                    }
                    if !uploaded_nodes.is_empty() {
                        let _commit_guard = if !task.drive_id.is_empty() && !drive_lock_held {
                            let lock = self.lock_for_drive(&task.drive_id);
                            Some(lock_mutex_owned_cancellable(lock, Some(&task_ctrl)).await?)
                        } else {
                            None
                        };
                        let _ = self
                            .db
                            .run_blocking_write(move |db| {
                                for n in &uploaded_nodes {
                                    let _ = db.upsert_node(n);
                                }
                                Ok(())
                            })
                            .await;
                    }
                }
            }
        }

        stats.duration_ms = t0.elapsed().as_millis();

        if !dry_run && stats.duplicate_conflicts_skipped > 0 {
            self.emit_log(
                "WARN",
                "DuplicateGuard",
                format!(
                    "任务 '{}' 树同步检测到 {} 个 STRM 位于云端重名目录/重名文件下，已自动跳过生成（请前往「网盘与目录树 → 重名检测与整合」合并后再同步，或按需强制生成）",
                    task.name, stats.duplicate_conflicts_skipped
                ),
            );
        }

        if !dry_run {
            let has_effective_activity = stats.strm_created > 0
                || stats.strm_updated > 0
                || stats.strm_deleted > 0
                || stats.folders_fast_deleted > 0
                || stats.meta_downloaded > 0
                || stats.meta_uploaded > 0
                || stats.meta_deleted_or_gc > 0
                || stats.duplicate_conflicts_skipped > 0
                || stats.circuit_breaker_triggered
                || !stats.errors.is_empty();
            if !skip_empty_history || has_effective_activity {
                task.last_run_at = Some(Utc::now());
                task.last_status = if was_cancelled {
                    format!(
                        "{} (已手动停止): +{} / -0 STRM ({}ms)",
                        mode_label, stats.strm_created, stats.duration_ms
                    )
                } else if stats.duplicate_conflicts_skipped > 0 {
                    format!(
                        "{}: +{} / -{} STRM, 跳过重名冲突 {} ({}ms)",
                        mode_label,
                        stats.strm_created,
                        stats.strm_deleted,
                        stats.duplicate_conflicts_skipped,
                        stats.duration_ms
                    )
                } else {
                    format!(
                        "{}: +{} / -{} STRM ({}ms)",
                        mode_label, stats.strm_created, stats.strm_deleted, stats.duration_ms
                    )
                };
                {
                    let _commit_guard = if !task.drive_id.is_empty() && !drive_lock_held {
                        let lock = self.lock_for_drive(&task.drive_id);
                        if was_cancelled {
                            tokio::time::timeout(
                                std::time::Duration::from_millis(250),
                                lock.lock_owned(),
                            )
                            .await
                            .ok()
                        } else {
                            Some(lock_mutex_owned_cancellable(lock, Some(&task_ctrl)).await?)
                        }
                    } else {
                        None
                    };
                    let task_to_save = task.clone();
                    let stats_to_save = stats.clone();
                    let _ = self
                        .db
                        .run_blocking_write(move |db| {
                            let _ = db.upsert_task(&task_to_save);
                            let _ = db.append_history(&stats_to_save);
                            Ok(())
                        })
                        .await;
                }
                let sync_mode = match mode {
                    SyncTriggerMode::FullTree => "full_tree",
                    SyncTriggerMode::FullLocal => "full_local",
                    SyncTriggerMode::IncrementalApi => "incremental",
                    SyncTriggerMode::RealtimeWebhook => "realtime_webhook",
                };
                let outcome = if !stats.errors.is_empty() {
                    "error"
                } else {
                    "success"
                };
                crate::metrics::record_sync_run(
                    sync_mode,
                    outcome,
                    stats.duration_ms as f64 / 1000.0,
                );
                self.emit_log(
                    "SUCCESS",
                    "TaskSync",
                    format!(
                        "任务 '{}' 「{}」完成：+{} / -{} STRM，元数据 +{}/-{}，耗时 {}ms",
                        task.name,
                        friendly_action,
                        stats.strm_created,
                        stats.strm_deleted,
                        stats.meta_downloaded,
                        stats.meta_deleted_or_gc,
                        stats.duration_ms
                    ),
                );
                crate::workflow::dispatch_internal_event(
                    self.clone(),
                    "task_completed",
                    if task.drive_id.is_empty() {
                        None
                    } else {
                        Some(task.drive_id.clone())
                    },
                    Some(task.id.clone()),
                    serde_json::json!({
                        "task_id": task.id,
                        "task_name": task.name,
                        "mode": mode_label,
                        "strm_created": stats.strm_created,
                        "strm_deleted": stats.strm_deleted,
                    }),
                );
                if stats.circuit_breaker_triggered {
                    crate::workflow::dispatch_internal_event(
                        self.clone(),
                        "circuit_breaker_triggered",
                        if task.drive_id.is_empty() {
                            None
                        } else {
                            Some(task.drive_id.clone())
                        },
                        Some(task.id.clone()),
                        serde_json::json!({
                            "task_id": task.id,
                            "task_name": task.name,
                        }),
                    );
                }
            }

            let pending_downstream = if !downstream_events.is_empty() || !extra_broadcasts.is_empty()
            {
                let protected_roots: Vec<String> = scanned_roots
                    .iter()
                    .flat_map(|(r, cp)| {
                        [
                            norm_slash_path(&r.to_string_lossy()),
                            norm_slash_path(cp),
                        ]
                    })
                    .collect();
                if !downstream_events.is_empty() {
                    self.record_downstream_media_activities(
                        &task,
                        &downstream_events,
                        stats.meta_deleted_or_gc,
                    )
                    .await;
                }
                Some(PendingTaskDownstream {
                    cfg,
                    task_name: task.name.clone(),
                    drive_id: task.drive_id.clone(),
                    protected_roots,
                    downstream_events,
                    summary_title: "StrmFlow 全量同步报告".into(),
                    broadcast_event: "sync_task".into(),
                    broadcast_title: "StrmFlow 同步任务完成".into(),
                    stats: stats.clone(),
                    extra_broadcasts,
                })
            } else {
                None
            };
            return Ok((stats, pending_downstream));
        }

        Ok((stats, None))
    }

    fn unique_sibling_tmp_path(dst: &Path) -> PathBuf {
        let parent = dst.parent().unwrap_or_else(|| Path::new("."));
        parent.join(format!(".strmflow_meta_{}.tmp", Uuid::new_v4().simple()))
    }

    fn replace_file_atomically(tmp_path: &Path, dst: &Path) -> std::io::Result<()> {
        match std::fs::rename(tmp_path, dst) {
            Ok(()) => Ok(()),
            Err(first_err) => {
                #[cfg(windows)]
                {
                    if dst.exists() {
                        let _ = std::fs::remove_file(dst);
                        if std::fs::rename(tmp_path, dst).is_ok() {
                            return Ok(());
                        }
                    }
                }
                Err(first_err)
            }
        }
    }

    fn atomic_write_file(dst: &Path, bytes: &[u8]) -> Result<()> {
        if let Some(p) = dst.parent() {
            std::fs::create_dir_all(p)?;
        }
        let tmp_path = Self::unique_sibling_tmp_path(dst);
        let res = (|| -> std::io::Result<()> {
            std::fs::write(&tmp_path, bytes)?;
            Self::replace_file_atomically(&tmp_path, dst)
        })();
        if res.is_err() {
            let _ = std::fs::remove_file(&tmp_path);
        }
        res?;
        Ok(())
    }

    fn atomic_copy_file(src: &Path, dst: &Path) -> Result<()> {
        if let Some(p) = dst.parent() {
            std::fs::create_dir_all(p)?;
        }
        let tmp_path = Self::unique_sibling_tmp_path(dst);
        let res = (|| -> std::io::Result<()> {
            std::fs::copy(src, &tmp_path)?;
            Self::replace_file_atomically(&tmp_path, dst)
        })();
        if res.is_err() {
            let _ = std::fs::remove_file(&tmp_path);
        }
        res?;
        Ok(())
    }

    /// Shared bounded concurrent SA-pooled metadata download runner used by both
    /// full sync and incremental sync (auto-adaptive streams, LocalMount limits,
    /// dynamic 429 concurrency backoff, optional job progress and cancellation).
    #[allow(clippy::too_many_arguments)]
    async fn run_concurrent_meta_downloads(
        &self,
        pending_meta_dls: Vec<PendingMetaDl>,
        drive_id: &str,
        read_pool: &ResolvedReadPool,
        num_threads: usize,
        meta_download_cap: usize,
        job_id: Option<&str>,
        task_ctrl: Option<&Arc<JobControl>>,
    ) -> MetaDownloadBatchOutcome {
        let orig_len = pending_meta_dls.len();
        let mut events: Vec<Option<DownstreamChangeEvent>> = vec![None; orig_len];
        let mut seen_dsts: HashSet<PathBuf> = HashSet::with_capacity(orig_len);
        let unique_dls: Vec<(usize, PendingMetaDl)> = pending_meta_dls
            .into_iter()
            .enumerate()
            .filter(|(_, item)| seen_dsts.insert(item.dst.clone()))
            .collect();
        let dl_total = unique_dls.len();
        let mut errors: Vec<String> = Vec::new();
        let mut downloaded = 0usize;
        let mut was_cancelled = false;

        if dl_total == 0 {
            return MetaDownloadBatchOutcome {
                was_cancelled,
                downloaded,
                events,
                errors,
            };
        }

        let all_local_mount = unique_dls.iter().all(|(_, i)| i.use_local_mount);
        let read_projects = crate::gdrive::count_distinct_projects(&read_pool.accounts);
        let is_auto_conc = num_threads == 0;
        let dl_conc = Self::resolve_meta_download_streams(
            num_threads,
            read_pool.accounts.len(),
            read_projects,
            meta_download_cap,
            all_local_mount,
            dl_total,
        );
        let mode_tag = if is_auto_conc { "自动" } else { "手动" };
        if let Some(jid) = job_id {
            self.update_job_progress(
                jid,
                format!(
                    "正在拉取元数据 0/{}（{} {} 流 · 载体 {} 号）",
                    dl_total,
                    mode_tag,
                    dl_conc,
                    read_pool.accounts.len()
                ),
                0,
                Some(dl_total),
            );
        }

        let limiter = AdaptiveSlotLimiter::new(dl_conc);
        let default_ctrl = task_ctrl.is_none().then(JobControl::new);
        let effective_ctrl: &JobControl = task_ctrl
            .map(|c| c.as_ref())
            .unwrap_or_else(|| default_ctrl.as_ref().unwrap());
        let done_cnt = Arc::new(AtomicUsize::new(0));
        let read_accts = read_pool.accounts.clone();
        let read_strat = read_pool.strategy;
        let read_cd = read_pool.cooldown_base_secs;
        let mut handles = Vec::with_capacity(dl_total);

        for (idx, item) in unique_dls {
            // Dynamic concurrency gate so 429 backoff shrinks active workers immediately
            let Some(slot_guard) = limiter.acquire(effective_ctrl).await else {
                was_cancelled = true;
                break;
            };
            let hub = self.gdrive.clone();
            let accts = read_accts.clone();
            let pkey = read_pool.pool_key.clone();
            let did = drive_id.to_string();
            let coord = self.clone();
            let jid_opt = job_id.map(|s| s.to_string());
            let dc = done_cnt.clone();
            let ctrl_opt = task_ctrl.cloned();
            let acct_n = accts.len();
            let lim = limiter.clone();

            handles.push(tokio::spawn(async move {
                let _slot_guard = slot_guard;
                if ctrl_opt.as_ref().is_some_and(|c| c.is_cancelled()) {
                    return None;
                }
                let res: Result<()> = async {
                    if item.use_local_mount {
                        let src = Self::join_rel(
                            Path::new(&item.local_mount_root),
                            &item.rel_path,
                        )?;
                        let dst = item.dst.clone();
                        tokio::task::spawn_blocking(move || -> Result<()> {
                            Self::atomic_copy_file(&src, &dst)
                        })
                        .await
                        .map_err(|e| anyhow!("元数据本地复制任务异常: {}", e))??;
                    } else {
                        let bytes = hub
                            .download_file_bytes_pooled(
                                &accts,
                                &pkey,
                                read_strat,
                                read_cd,
                                &did,
                                &item.node.id,
                            )
                            .await?;
                        let dst = item.dst.clone();
                        tokio::task::spawn_blocking(move || -> Result<()> {
                            Self::atomic_write_file(&dst, &bytes)
                        })
                        .await
                        .map_err(|e| anyhow!("元数据本地写入任务异常: {}", e))??;
                    }
                    Ok(())
                }
                .await;
                match &res {
                    Ok(()) => {
                        lim.record_success();
                    }
                    Err(e) => {
                        if !item.use_local_mount
                            && GoogleDriveHub::classify_error(&e.to_string())
                                == PoolErrorKind::RateLimited
                        {
                            if let Some((prev, next)) = lim.record_rate_limit() {
                                coord.emit_log(
                                    "WARN",
                                    "SyncMeta",
                                    format!(
                                        "元数据并发拉取检测到连续 429 限流，本轮自动降速：{} → {} 并发",
                                        prev, next
                                    ),
                                );
                            }
                        }
                    }
                }
                let done = dc.fetch_add(1, Ordering::Relaxed) + 1;
                if let Some(ref jid) = jid_opt {
                    if done % 10 == 0 || done == dl_total {
                        let cur_c = lim.current_cap();
                        coord.update_job_progress(
                            jid,
                            format!(
                                "正在并发拉取元数据 {}/{}（{} {} 并发 · {} 账号）",
                                done, dl_total, mode_tag, cur_c, acct_n
                            ),
                            done,
                            Some(dl_total),
                        );
                    }
                }
                Some((idx, item, res))
            }));
        }

        for h in handles {
            if let Ok(Some((idx, item, res))) = h.await {
                match res {
                    Ok(()) => {
                        downloaded += 1;
                        events[idx] = Some(DownstreamChangeEvent {
                            action: if item.is_overwrite {
                                "update_meta".into()
                            } else {
                                "create".into()
                            },
                            media_kind: "metadata".into(),
                            is_dir: false,
                            cloud_rel_path: item.full_cp,
                            local_path: item.dst.to_string_lossy().to_string(),
                            file_size: item.node.size,
                        });
                    }
                    Err(e) => errors.push(format!("{}: {}", item.rel_path, e)),
                }
            }
        }

        MetaDownloadBatchOutcome {
            was_cancelled,
            downloaded,
            events,
            errors,
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn stage_or_upload_cloud_meta_item(
        &self,
        task: &SyncTask,
        acc: &GoogleAccount,
        node: &CloudNode,
        full_cp: &str,
        rel_path: &str,
        strm_root: &Path,
        upload_exts: &HashSet<String>,
        dry_run: bool,
        stats: &mut SyncExecutionStats,
        pending_meta_dls: &mut Vec<PendingMetaDl>,
        staged_meta_dsts: &mut HashSet<PathBuf>,
        deferred_uploaded_nodes: &mut Vec<CloudNode>,
    ) -> Option<usize> {
        let dst = match Self::join_rel(strm_root, rel_path) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!(
                    rel = %rel_path,
                    error = %e,
                    "Skipping unsafe metadata path in incremental sync"
                );
                stats.errors.push(format!("{}: {}", rel_path, e));
                return None;
            }
        };
        let dst_probe = dst.clone();
        let expected_md5 = node.md5_checksum.clone();
        let expected_size = node.size;
        let (local_exists, same_content, local_mtime) = match tokio::task::spawn_blocking(move || {
            let local_exists = dst_probe.exists();
            let same_content = if local_exists {
                if !expected_md5.is_empty() {
                    compute_file_md5(&dst_probe)
                        .map(|m| m.eq_ignore_ascii_case(&expected_md5))
                        .unwrap_or(false)
                } else {
                    dst_probe.metadata().map(|m| m.len() as i64).unwrap_or(-1) == expected_size
                }
            } else {
                false
            };
            let local_mtime = dst_probe
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            (local_exists, same_content, local_mtime)
        })
        .await
        {
            Ok(tuple) => tuple,
            Err(e) => {
                stats.errors.push(format!("{}: {}", rel_path, e));
                return None;
            }
        };
        let ext = file_ext_lower(&node.name);
        let can_upload = upload_exts.contains(&ext) && !is_stream_tech_cache(&node.name);

        let dec = evaluate_alive_metadata(
            task,
            true,
            local_exists,
            same_content,
            node.modified_time,
            local_mtime,
            false,
            can_upload,
        );

        match dec {
            AliveMetaDecision::DownloadFromCloud | AliveMetaDecision::OverwriteLocalFromCloud => {
                if !staged_meta_dsts.insert(dst.clone()) {
                    return None;
                }
                if dry_run {
                    stats.meta_downloaded += 1;
                    if stats.sample_actions.len() < 40 {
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
                });
                Some(idx)
            }
            AliveMetaDecision::UploadOverwriteToCloud => {
                if dry_run {
                    stats.meta_uploaded += 1;
                    return None;
                }
                let dst_read = dst.clone();
                if let Ok(Ok(bytes)) =
                    tokio::task::spawn_blocking(move || std::fs::read(&dst_read)).await
                {
                    match self
                        .gdrive
                        .upload_metadata_file(
                            acc,
                            &node.drive_id,
                            &node.parent_id,
                            Some(&node.id),
                            &node.name,
                            &bytes,
                        )
                        .await
                    {
                        Ok(up_node) => {
                            let _ = self
                                .db
                                .record_self_upload(&up_node.id, &up_node.md5_checksum)
                                .await;
                            deferred_uploaded_nodes.push(up_node);
                            stats.meta_uploaded += 1;
                        }
                        Err(e) => stats.errors.push(e.to_string()),
                    }
                }
                None
            }
            _ => None,
        }
    }

    pub async fn approve_pending_batch(&self, batch_id: &str) -> Result<SyncExecutionStats> {
        let t0 = Instant::now();
        let batch = self
            .db
            .get_pending_approval(batch_id)
            .await?
            .ok_or_else(|| anyhow!("Pending approval batch '{}' not found", batch_id))?;
        let task = self.db.get_task(&batch.task_id).await?;
        let strm_root = task
            .as_ref()
            .map(|t| PathBuf::from(&t.strm_output_dir))
            .unwrap_or_default();
        let protect_subs = task
            .as_ref()
            .map(|t| t.protect_subtitles_on_delete)
            .unwrap_or(false);
        let meta_exts = task
            .as_ref()
            .map(|t| parse_ext_set(&t.meta_exts))
            .unwrap_or_default();

        let drive_id = task
            .as_ref()
            .map(|t| t.drive_id.clone())
            .unwrap_or_default();
        // Acquire `strm_dir_locks` for ALL effective task STRM roots (including absolute
        // `folder_mappings[*].strm_sub_dir` overrides and overlapping parent/child subtrees) FIRST
        // (strict ordering: `strm_dir_locks` -> `drive_locks`) and hold it across the ENTIRE
        // `spawn_blocking` deletion loop so local deletions are serialized against concurrent full
        // syncs and incremental syncs.
        let task_strm_roots: Vec<PathBuf> = task
            .as_ref()
            .map(Self::collect_task_strm_roots)
            .unwrap_or_default();
        let _fs_guard = if !task_strm_roots.is_empty() {
            Some(
                self.lock_for_strm_dirs_cancellable(&task_strm_roots, None)
                    .await?,
            )
        } else {
            None
        };
        // Briefly acquire and release `drive_locks` as a write-barrier so any in-flight locked SQLite
        // commit on this drive finishes before local deletions begin, without holding `drive_locks` across disk I/O.
        if !drive_id.is_empty() {
            let lock = self.lock_for_drive(&drive_id);
            let _drive_guard = lock.lock_owned().await;
        }

        // Re-verify the batch is still present after acquiring the drive lock so concurrent
        // approvals cannot double-execute.
        let batch = self
            .db
            .get_pending_approval(batch_id)
            .await?
            .ok_or_else(|| anyhow!("Pending approval batch '{}' not found", batch_id))?;

        let mut stats = SyncExecutionStats {
            task_id: batch.task_id.clone(),
            task_name: batch.task_name.clone(),
            mode: "delete_approved".into(),
            ..Default::default()
        };

        let delete_folder_paths = batch.delete_folder_paths;
        let delete_strm_paths = batch.delete_strm_paths;
        let batch_id_owned = batch_id.to_string();
        let (strm_deleted, meta_deleted_or_gc, folders_fast_deleted) =
            tokio::task::spawn_blocking(move || -> Result<(usize, usize, usize)> {
                let mut strm_deleted = 0usize;
                let mut meta_deleted_or_gc = 0usize;
                let mut folders_fast_deleted = 0usize;

                for fp in &delete_folder_paths {
                    let p = PathBuf::from(fp);
                    if p.exists() && !strm_root.as_os_str().is_empty() {
                        let r = smart_delete_local_folder_subtree(
                            &strm_root,
                            &p,
                            &meta_exts,
                            protect_subs,
                            true,
                            false,
                        )?;
                        strm_deleted += r.deleted_strm_count;
                        meta_deleted_or_gc += r.deleted_meta_count;
                        if r.used_direct_fastpath {
                            folders_fast_deleted += 1;
                        }
                    }
                }
                let mut deleted_strms: Vec<PathBuf> = Vec::new();
                for sp_s in &delete_strm_paths {
                    let sp = PathBuf::from(sp_s);
                    if sp.exists() {
                        std::fs::remove_file(&sp).map_err(|e| {
                            anyhow!(
                                "删除挂起批准批次 '{}' 的 STRM 文件失败 ({}): {}",
                                batch_id_owned,
                                sp.display(),
                                e
                            )
                        })?;
                        strm_deleted += 1;
                        deleted_strms.push(sp);
                    }
                }
                if !strm_root.as_os_str().is_empty() && !deleted_strms.is_empty() {
                    if let Ok(gc) = gc_after_strms_deleted_batch(
                        &strm_root,
                        &deleted_strms,
                        protect_subs,
                        true,
                        false,
                    ) {
                        meta_deleted_or_gc += gc.len();
                    }
                }
                Ok((strm_deleted, meta_deleted_or_gc, folders_fast_deleted))
            })
            .await
            .map_err(|e| anyhow!("审批删除执行任务异常: {}", e))??;

        stats.strm_deleted = strm_deleted;
        stats.meta_deleted_or_gc = meta_deleted_or_gc;
        stats.folders_fast_deleted = folders_fast_deleted;
        // Only remove the pending approval row once all local deletions succeeded so failed
        // deletes never silently drop the approval batch.
        let _ = self.db.take_pending_approval(batch_id).await?;
        stats.duration_ms = t0.elapsed().as_millis();
        self.db.append_history(&stats).await?;
        let outcome = if !stats.errors.is_empty() {
            "error"
        } else {
            "success"
        };
        crate::metrics::record_sync_run(
            "approval_execute",
            outcome,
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

    pub fn normalize_monitor_prefix(drive_name: &str, raw_monitor_path: &str) -> String {
        let clean = raw_monitor_path.trim().replace('\\', "/");
        let trimmed = clean.trim_matches('/');
        if trimmed.is_empty() {
            return format!("/{}", drive_name);
        }
        if trimmed == drive_name || trimmed.starts_with(&format!("{}/", drive_name)) {
            format!("/{}", trimmed)
        } else {
            format!("/{}/{}", drive_name, trimmed)
        }
    }

    pub fn strip_monitor_scope(full_cloud_path: &str, monitor_prefix: &str) -> Option<String> {
        let p = full_cloud_path.trim_end_matches('/');
        let m = monitor_prefix.trim_end_matches('/');
        if p == m {
            return Some(String::new());
        }
        let with_slash = format!("{}/", m);
        if p.starts_with(&with_slash) {
            return Some(p[with_slash.len()..].to_string());
        }
        None
    }

    async fn record_downstream_media_activities(
        &self,
        task: &SyncTask,
        events: &[DownstreamChangeEvent],
        total_meta_gc: usize,
    ) {
        let now_str = Utc::now().to_rfc3339();
        let mut records = Vec::new();
        let mut gc_assigned = false;
        for ev in events {
            if ev.media_kind != "strm" && !(ev.media_kind == "folder" && ev.action == "delete") {
                continue;
            }
            let action = if ev.media_kind == "folder" && ev.action == "delete" {
                "folder_deleted"
            } else if ev.action == "delete" {
                "deleted"
            } else if ev.action == "wash_upgrade" {
                "updated"
            } else {
                "added"
            };
            let rel_source = if !ev.cloud_rel_path.is_empty() {
                ev.cloud_rel_path.as_str()
            } else {
                ev.local_path.as_str()
            };
            let (title, ep, fname) = parse_media_title_and_episode(rel_source);
            let gc_for_row = if (action == "deleted" || action == "folder_deleted") && !gc_assigned {
                gc_assigned = true;
                total_meta_gc
            } else {
                0
            };
            records.push(MediaActivityRecord {
                id: 0,
                created_at: now_str.clone(),
                task_id: task.id.clone(),
                task_name: task.name.clone(),
                action: action.to_string(),
                media_title: if title.is_empty() { fname.clone() } else { title },
                episode_label: ep,
                file_name: fname,
                rel_path: rel_source.to_string(),
                file_size: ev.file_size,
                meta_gc_count: gc_for_row,
                poster_url: None,
                emby_web_url: None,
            });
            if records.len() >= 60 {
                break;
            }
        }
        let _ = self.db.append_media_activities(&records).await;
    }

    pub fn coalesce_raw_changes(raw_changes: Vec<DriveChangeEntry>) -> Vec<DriveChangeEntry> {
        let mut last_idx_by_id: HashMap<String, usize> = HashMap::with_capacity(raw_changes.len());
        for (idx, ch) in raw_changes.iter().enumerate() {
            last_idx_by_id.insert(ch.file_id.clone(), idx);
        }
        raw_changes
            .into_iter()
            .enumerate()
            .filter_map(|(idx, ch)| {
                if last_idx_by_id.get(&ch.file_id).copied() == Some(idx) {
                    Some(ch)
                } else {
                    None
                }
            })
            .collect()
    }

    /// Smart anti-wipeout circuit breaker evaluation.
    /// - Uses net deletes (`planned_deletes - planned_creates`) so show renames / moves never false-trigger.
    /// - Percentage guard requires both a meaningful library (`total_existing >= 100`) and a minimum floor (`>= 50` net deletes)
    ///   so deleting 1~2 regular shows (12~48 eps) never interrupts daily usage.
    /// - Still catches 100% library wipeouts even on smaller tasks (`total_existing >= 20 && net_deletes >= total_existing`).
    pub fn should_trigger_circuit_breaker(
        enabled: bool,
        max_delete_count: usize,
        max_delete_ratio: f64,
        planned_deletes: usize,
        planned_creates: usize,
        total_existing_strms: usize,
    ) -> Option<String> {
        if !enabled || planned_deletes == 0 {
            return None;
        }
        let net_deletes = planned_deletes.saturating_sub(planned_creates);
        if net_deletes == 0 {
            return None;
        }
        if total_existing_strms >= 20 && net_deletes >= total_existing_strms {
            return Some(format!(
                "单次净删除 {} 个 STRM（拟清空全部 {} 个存量），已触发防炸库熔断等待确认",
                net_deletes, total_existing_strms
            ));
        }
        if net_deletes > max_delete_count {
            return Some(format!(
                "单次净删除 {} 个 STRM（超过数量上限 {} 个），已挂起等待确认",
                net_deletes, max_delete_count
            ));
        }
        let ratio_floor = 50usize.min(max_delete_count.max(1));
        if total_existing_strms >= 100 && net_deletes >= ratio_floor {
            let ratio = net_deletes as f64 / total_existing_strms as f64;
            if ratio > max_delete_ratio {
                return Some(format!(
                    "单次净删除 {} 个 STRM（占存量 {:.1}%，超过 {:.0}% 保护比例），已挂起等待确认",
                    net_deletes,
                    ratio * 100.0,
                    max_delete_ratio * 100.0
                ));
            }
        }
        None
    }

    fn join_rel(base: &Path, rel: &str) -> Result<PathBuf> {
        safe_join_under_root(base, rel)
    }

    fn format_human_bytes(bytes: i64) -> String {
        if bytes <= 0 {
            return "0 B".to_string();
        }
        let units = ["B", "KB", "MB", "GB", "TB"];
        let mut val = bytes as f64;
        let mut idx = 0usize;
        while val >= 1024.0 && idx < units.len() - 1 {
            val /= 1024.0;
            idx += 1;
        }
        if idx >= 2 {
            format!("{:.2} {}", val, units[idx])
        } else {
            format!("{:.0} {}", val, units[idx])
        }
    }

    fn make_conflict_rename(orig_name: &str, existing_names: &HashSet<String>) -> String {
        let (stem, ext) = match orig_name.rfind('.') {
            Some(pos) if pos > 0 => (&orig_name[..pos], &orig_name[pos..]),
            _ => (orig_name, ""),
        };
        for n in 2..1000usize {
            let cand = format!("{} (conflict-{}){}", stem, n, ext);
            if !existing_names.contains(&cand) {
                return cand;
            }
        }
        format!(
            "{} (conflict-{}){}",
            stem,
            &Uuid::new_v4().simple().to_string()[..6],
            ext
        )
    }

    fn resolve_path_in_map(
        nodes: &HashMap<String, CloudNode>,
        start_id: &str,
    ) -> (String, usize) {
        let mut segs: Vec<String> = Vec::new();
        let mut cur = start_id.to_string();
        let mut seen: HashSet<String> = HashSet::new();
        for _ in 0..64 {
            if cur.is_empty() || !seen.insert(cur.clone()) {
                break;
            }
            if let Some(node) = nodes.get(&cur) {
                if !node.name.is_empty() {
                    segs.push(Database::sanitize_drive_segment(&node.name));
                }
                if node.parent_id.is_empty() || node.id == node.parent_id {
                    break;
                }
                cur = node.parent_id.clone();
            } else {
                break;
            }
        }
        segs.reverse();
        let depth = segs.len();
        let path = if segs.is_empty() {
            format!("/_unresolved/{}", start_id)
        } else {
            format!("/{}", segs.join("/"))
        };
        (path, depth)
    }

    fn resolve_path_cached(
        nodes: &HashMap<String, CloudNode>,
        cache: &mut HashMap<String, (String, usize)>,
        start_id: &str,
    ) -> (String, usize) {
        if let Some(hit) = cache.get(start_id) {
            return hit.clone();
        }
        let mut chain: Vec<&str> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut cur = start_id;
        let mut base: Option<(String, usize)> = None;
        let mut hit_cycle_or_limit = false;
        let mut reached_end = false;

        for _ in 0..64 {
            if cur.is_empty() {
                reached_end = true;
                break;
            }
            if !seen.insert(cur) {
                hit_cycle_or_limit = true;
                break;
            }
            if let Some(cached) = cache.get(cur) {
                base = Some(cached.clone());
                reached_end = true;
                break;
            }
            if let Some(node) = nodes.get(cur) {
                chain.push(cur);
                if node.parent_id.is_empty() || node.id == node.parent_id {
                    reached_end = true;
                    break;
                }
                cur = node.parent_id.as_str();
            } else {
                reached_end = true;
                break;
            }
        }

        if !reached_end && !cur.is_empty() && nodes.contains_key(cur) {
            hit_cycle_or_limit = true;
        }

        if hit_cycle_or_limit || base.as_ref().map_or(0, |b| b.1) + chain.len() > 64 {
            return Self::resolve_path_in_map(nodes, start_id);
        }

        let (mut cur_path, mut cur_depth) = match base {
            Some((p, d)) if d > 0 => (p, d),
            _ => (String::new(), 0usize),
        };

        for &nid in chain.iter().rev() {
            let node = &nodes[nid];
            if !node.name.is_empty() {
                let seg = Database::sanitize_drive_segment(&node.name);
                if cur_depth == 0 {
                    cur_path = format!("/{}", seg);
                } else {
                    cur_path = format!("{}/{}", cur_path, seg);
                }
                cur_depth += 1;
            }
            let entry = if cur_depth == 0 {
                (format!("/_unresolved/{}", nid), 0)
            } else {
                (cur_path.clone(), cur_depth)
            };
            cache.insert(nid.to_string(), entry);
        }

        if let Some(hit) = cache.get(start_id) {
            hit.clone()
        } else {
            let res = (format!("/_unresolved/{}", start_id), 0);
            cache.insert(start_id.to_string(), res.clone());
            res
        }
    }

    fn resolve_node_path_with_dir_cache(
        nodes: &HashMap<String, CloudNode>,
        dir_cache: &mut HashMap<String, (String, usize)>,
        node: &CloudNode,
    ) -> (String, usize) {
        if node.is_dir {
            return Self::resolve_path_cached(nodes, dir_cache, &node.id);
        }
        if node.parent_id.is_empty() || node.id == node.parent_id {
            if node.name.is_empty() {
                return (format!("/_unresolved/{}", node.id), 0);
            }
            return (
                format!("/{}", Database::sanitize_drive_segment(&node.name)),
                1,
            );
        }
        let (ppath, pdepth) = Self::resolve_path_cached(nodes, dir_cache, &node.parent_id);
        if pdepth >= 64 {
            return Self::resolve_path_in_map(nodes, &node.id);
        }
        if node.name.is_empty() {
            return if pdepth == 0 {
                (format!("/_unresolved/{}", node.id), 0)
            } else {
                (ppath, pdepth)
            };
        }
        let seg = Database::sanitize_drive_segment(&node.name);
        if pdepth == 0 {
            (format!("/{}", seg), 1)
        } else {
            (format!("{}/{}", ppath, seg), pdepth + 1)
        }
    }

    fn is_video_filename_for_dedupe(name: &str) -> bool {
        let ext = file_ext_lower(name);
        matches!(
            ext.as_str(),
            ".mkv"
                | ".mp4"
                | ".avi"
                | ".ts"
                | ".m2ts"
                | ".iso"
                | ".mov"
                | ".wmv"
                | ".flv"
                | ".rmvb"
                | ".webm"
                | ".mpg"
                | ".mpeg"
                | ".m4v"
                | ".bdmv"
        )
    }

    fn format_unix_ts_short(ts: i64) -> String {
        if ts <= 0 {
            return "未知时间".to_string();
        }
        chrono::DateTime::from_timestamp(ts, 0)
            .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_else(|| ts.to_string())
    }

    /// One-click Drive Duplicate Consolidation (Merge Folders + Dedupe Files + Clean 0B Files & Empty Dirs).
    /// - `dry_run = true`: runs exact same graph simulation in memory with zero cloud/DB writes.
    /// - `dry_run = false`: strictly enforces writable accounts (non-read-only & manager/content_manager),
    ///   only trashes (`trashed = true`), and verifies empty folders live against Google Drive API before trashing.
    /// Spawn a background cloud deduplication / merge job for a drive.
    /// Returns `Ok(true)` if a new background job was started, or `Ok(false)` if a `drive_dedupe`
    /// job is already running on this drive. Validates drive & writable accounts synchronously.
    pub async fn spawn_reconcile_drive_duplicates(
        &self,
        drive_id: &str,
        mut opts: DriveDedupeOptions,
    ) -> Result<bool> {
        opts.dry_run = false;
        if self.has_active_job("drive_dedupe", drive_id) {
            return Ok(false);
        }

        let drive_id_owned = drive_id.to_string();
        let (drive, acc) = self
            .db
            .run_blocking(move |db| {
                let drive = db
                    .get_drive(&drive_id_owned)?
                    .ok_or_else(|| anyhow!("Drive '{}' not found", drive_id_owned))?;
                let acc = db
                    .get_account(&drive.account_id)?
                    .ok_or_else(|| anyhow!("Google account '{}' not found", drive.account_id))?;
                Ok((drive, acc))
            })
            .await?;

        let explicit_wp = if opts.write_pool_id.trim().is_empty() {
            None
        } else {
            Some(opts.write_pool_id.trim())
        };
        let (write_accts, _, _, _) = self
            .resolve_drive_write_pool(&drive, &acc, explicit_wp, true)
            .await;

        if write_accts.is_empty() {
            if explicit_wp.is_some() {
                bail!(
                    "所选写入号池内没有可用的内容管理员/管理员账号（可能均已开启只读保护锁或仅为查看者），无法执行真实云端整合"
                );
            }
            bail!(
                "账号 '{}' 已开启只读保护锁或缺少写权限，且当前网盘号池内无可用内容管理员账号，无法执行真实云端整合（可先使用 Dry-Run 预览，或配置内容管理员可写号池 / 关闭主账号只读锁）",
                acc.name
            );
        }

        let eff_write_conc = Self::resolve_cloud_write_streams(
            opts.concurrency,
            write_accts.len(),
            opts.allow_over_cap,
        );
        let init_phase = format!(
            "正在合并同名目录与清理重复文件（{} 写入流 · 载体 {} 可写号）...",
            eff_write_conc,
            write_accts.len()
        );
        let job_guard = self.begin_job(
            "drive_dedupe",
            &drive.drive_id,
            &drive.drive_name,
            "一键整合去重",
            &init_phase,
        );
        let coord = self.clone();
        let did = drive.drive_id.clone();
        let dname = drive.drive_name.clone();
        tokio::spawn(async move {
            let _guard = job_guard;
            let jid = _guard.id().to_string();
            let ctrl = _guard.control();
            if let Err(e) = coord
                .reconcile_drive_duplicates_with_job(&did, &opts, Some((jid, ctrl)), None)
                .await
            {
                coord.emit_log(
                    "ERROR",
                    "Dedupe",
                    format!("网盘 '{}' 一键整合失败: {}", dname, e),
                );
            }
        });
        Ok(true)
    }

    pub async fn reconcile_drive_duplicates(
        &self,
        drive_id: &str,
        opts: &DriveDedupeOptions,
    ) -> Result<DriveDedupeReport> {
        self.reconcile_drive_duplicates_with_control(drive_id, opts, None)
            .await
    }

    pub async fn reconcile_drive_duplicates_with_control(
        &self,
        drive_id: &str,
        opts: &DriveDedupeOptions,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<DriveDedupeReport> {
        self.reconcile_drive_duplicates_with_job(drive_id, opts, None, parent_ctrl)
            .await
    }

    async fn reconcile_drive_duplicates_with_job(
        &self,
        drive_id: &str,
        opts: &DriveDedupeOptions,
        existing_job: Option<(String, Arc<JobControl>)>,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<DriveDedupeReport> {
        let maint_lock = self.maintenance_lock_for_drive(drive_id);
        let _maint_guard = lock_mutex_cancellable(&maint_lock, parent_ctrl).await?;

        let drive_id_owned = drive_id.to_string();
        let (drive, acc) = self
            .db
            .run_blocking(move |db| {
                let drive = db
                    .get_drive(&drive_id_owned)?
                    .ok_or_else(|| anyhow!("Drive '{}' not found", drive_id_owned))?;
                let acc = db
                    .get_account(&drive.account_id)?
                    .ok_or_else(|| anyhow!("Google account '{}' not found", drive.account_id))?;
                Ok((drive, acc))
            })
            .await?;

        let (read_accts, read_pkey, read_strat, _rc, read_cd) =
            self.resolve_drive_read_pool(&drive, &acc).await;
        let explicit_wp = if opts.write_pool_id.trim().is_empty() {
            None
        } else {
            Some(opts.write_pool_id.trim())
        };
        let (write_accts, write_pkey, write_strat, write_cd) = self
            .resolve_drive_write_pool(&drive, &acc, explicit_wp, true)
            .await;

        if !opts.dry_run && write_accts.is_empty() {
            if explicit_wp.is_some() {
                bail!(
                    "所选写入号池内没有可用的内容管理员/管理员账号（可能均已开启只读保护锁或仅为查看者），无法执行真实云端整合"
                );
            }
            bail!(
                "账号 '{}' 已开启只读保护锁或缺少写权限，且当前网盘号池内无可用内容管理员账号，无法执行真实云端整合（可先使用 Dry-Run 预览，或配置内容管理员可写号池 / 关闭主账号只读锁）",
                acc.name
            );
        }

        let eff_write_conc = Self::resolve_cloud_write_streams(
            opts.concurrency,
            write_accts.len(),
            opts.allow_over_cap,
        );

        let (_owned_dedupe_job, dedupe_job_id, dedupe_ctrl) = if let Some((jid, ctrl)) = existing_job
        {
            if let Some(p) = parent_ctrl {
                p.link_child(&ctrl);
            }
            (None, Some(jid), Some(ctrl))
        } else if !opts.dry_run {
            let init_phase = format!(
                "正在合并同名目录与清理重复文件（{} 写入流 · 载体 {} 可写号）...",
                eff_write_conc,
                write_accts.len()
            );
            let g = self.begin_job(
                "drive_dedupe",
                &drive.drive_id,
                &drive.drive_name,
                "一键整合去重",
                &init_phase,
            );
            let jid = g.id().to_string();
            let ctrl = g.control();
            if let Some(p) = parent_ctrl {
                p.link_child(&ctrl);
            }
            (Some(g), Some(jid), Some(ctrl))
        } else if let Some(p) = parent_ctrl {
            let ctrl = Arc::new(JobControl::new());
            p.link_child(&ctrl);
            (None, None, Some(ctrl))
        } else {
            (None, None, None)
        };

        // Read a consistent drive node snapshot under a short `drive_locks` critical section,
        // then immediately drop `drive_locks` before running cloud dedupe mutations.
        let nodes_vec = {
            let lock = self.lock_for_drive(drive_id);
            let _guard = lock_mutex_cancellable(&lock, dedupe_ctrl.as_deref()).await?;
            self.db.list_all_drive_nodes(drive_id).await?
        };
        let (mut report, rclone_hints) = self
            .execute_dedupe_on_nodes(
                &drive,
                Arc::new(read_accts),
                read_pkey,
                read_strat,
                read_cd,
                Arc::new(write_accts),
                write_pkey,
                write_strat,
                write_cd,
                eff_write_conc,
                nodes_vec,
                opts,
                dedupe_ctrl.as_deref(),
                dedupe_job_id.as_deref(),
            )
            .await?;

        if !opts.dry_run {
            let total_ops = report.dirs_merged
                + report.children_moved
                + report.duplicate_dirs_trashed
                + report.identical_files_trashed
                + report.mismatch_files_trashed
                + report.mismatch_files_renamed
                + report.zero_byte_files_trashed
                + report.empty_dirs_trashed;
            self.emit_log(
                if report.errors.is_empty() {
                    "SUCCESS"
                } else {
                    "WARN"
                },
                "Dedupe",
                format!(
                    "网盘 '{}' 一键整合完成：合并目录 {}（移动子项 {}，回收空壳 {}），去重一致文件 {}，冲突处理(回收 {}/改名 {}/跳过 {})，回收0B文件 {}，回收空目录 {}，错误 {}，耗时 {}ms",
                    drive.drive_name,
                    report.dirs_merged,
                    report.children_moved,
                    report.duplicate_dirs_trashed,
                    report.identical_files_trashed,
                    report.mismatch_files_trashed,
                    report.mismatch_files_renamed,
                    report.mismatch_groups_skipped,
                    report.zero_byte_files_trashed,
                    report.empty_dirs_trashed,
                    report.errors.len(),
                    report.duration_ms
                ),
            );
            // If bulk dedupe generated >=500 cloud mutations on a Shared Drive, immediately run a fast
            // pooled two-phase lockless full-tree refresh to advance `start_page_token` to latest so
            // subsequent incremental syncs / PreTreeSyncCatchup do not choke replaying tens of thousands
            // of self-generated changes.
            let dedupe_cancelled = dedupe_ctrl
                .as_deref()
                .map(|c| c.is_cancelled())
                .unwrap_or(false);
            let did_bulk_tree_refresh = total_ops >= 500 && drive.is_team_drive && !dedupe_cancelled;
            if did_bulk_tree_refresh {
                if let Some(ref jid) = dedupe_job_id {
                    self.update_job_progress(
                        jid,
                        format!(
                            "整合完成（{} 项），正在并发刷新目录树并推进增量游标...",
                            total_ops
                        ),
                        total_ops,
                        Some(total_ops),
                    );
                }
                self.emit_log(
                    "INFO",
                    "Dedupe",
                    format!(
                        "网盘 '{}' 本次整合产生 {} 项云端变更，自动并发刷新目录树并推进游标以避免后续增量回放积压...",
                        drive.drive_name, total_ops
                    ),
                );
                match self
                    .pull_drive_full_tree_two_phase(
                        drive_id,
                        dedupe_job_id.as_deref(),
                        false,
                        false,
                        true,
                    )
                    .await
                {
                    Ok(Some(_)) => {}
                    Ok(None) => {
                        self.emit_log(
                            "WARN",
                            "Dedupe",
                            format!(
                                "网盘 '{}' 整合后自动刷新游标已手动停止（可手动点一次拉取目录树）",
                                drive.drive_name
                            ),
                        );
                    }
                    Err(e) => {
                        self.emit_log(
                            "WARN",
                            "Dedupe",
                            format!(
                                "网盘 '{}' 整合后自动刷新游标未完成（可手动点一次拉取目录树）: {}",
                                drive.drive_name, e
                            ),
                        );
                    }
                }
            }
            drop(_maint_guard);
            // For smaller dedupe runs (<500 ops or non-team-drive), trigger a locked incremental
            // catchup so SQLite `gd_nodes`, `start_page_token`, and local STRM files stay
            // atomically in sync without ever mutating `gd_nodes` unlocked during cloud writes.
            if !did_bulk_tree_refresh && total_ops > 0 {
                let has_token = self
                    .db
                    .get_drive(drive_id)
                    .await
                    .ok()
                    .flatten()
                    .map(|d| !d.start_page_token.trim().is_empty())
                    .unwrap_or(false);
                if has_token {
                    if let Err(e) = self
                        .run_drive_incremental_sync_with_job(
                            drive_id,
                            "DedupeCatchup",
                            false,
                            dedupe_job_id.as_deref(),
                            dedupe_ctrl.as_deref(),
                        )
                        .await
                    {
                        self.emit_log(
                            "WARN",
                            "Dedupe",
                            format!(
                                "网盘 '{}' 整合后增量同步追平未完成（将在下轮增量自动补齐）: {}",
                                drive.drive_name, e
                            ),
                        );
                    }
                }
            }
            if total_ops > 0 && !rclone_hints.is_empty() {
                if let Ok(cfg) = self.db.load_config() {
                    let rc_logs = self
                        .dispatcher
                        .notify_rclone(
                            &cfg.rclone_shared_mappings,
                            &cfg.rclone_targets,
                            &rclone_hints,
                            true,
                        )
                        .await;
                    for msg in rc_logs {
                        self.emit_log("INFO", "Rclone", msg.clone());
                        if report.actions.len() < 320 {
                            report.actions.push(DedupeActionItem {
                                kind: "rclone_refresh".into(),
                                path: drive.drive_name.clone(),
                                node_id: String::new(),
                                detail: msg,
                            });
                        }
                    }
                }
            }
        }

        Ok(report)
    }

    #[allow(clippy::too_many_arguments)]
    async fn execute_dedupe_on_nodes(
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
        let mut nodes_map: HashMap<String, CloudNode> = nodes_vec
            .into_iter()
            .map(|n| (n.id.clone(), n))
            .collect();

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

        let in_scope = |path: &str| -> bool {
            path == scope_prefix || path.starts_with(&scope_child_prefix)
        };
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

        let push_action =
            |report: &mut DriveDedupeReport, kind: &str, path: String, node_id: String, detail: String| {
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
                                    let sub_group_path =
                                        format!("{}/{}", prim_path.trim_end_matches('/'), child.name);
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
                                        &w_accts,
                                        &w_pk,
                                        write_strat,
                                        write_cd,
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
                                            format!("从重复目录 {} 移入主目录 {}", sec_id, primary_id),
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
                                &read_accts,
                                &read_pkey,
                                read_strat,
                                read_cd,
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
                        let existing_sibling_names = sibling_names_cache
                            .entry(pid.clone())
                            .or_insert_with(|| {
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
                                    &w_accts,
                                    &w_pk,
                                    write_strat,
                                    write_cd,
                                    &did,
                                    node_id,
                                    new_name,
                                )
                                .await
                            }
                        };
                        let done = dc.fetch_add(1, Ordering::Relaxed) + 1;
                        if let Some(ref jid) = jid_owned {
                            if done % 5 == 0 || done == total_ops {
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
                                    &r_accts, &r_pk, read_strat, read_cd, &drv_id, is_td, &did,
                                )
                                .await
                            {
                                Ok(true) => (
                                    did,
                                    dpath,
                                    Err("云端实查存在未同步子项".to_string()),
                                ),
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
            let (npath, _) =
                Self::resolve_node_path_with_dir_cache(&nodes_map, &mut path_cache, n);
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

    /// Computes metadata download streams using the empirically calibrated Stream x Carrier model:
    /// - Local mount copy (`use_local_mount`): Auto caps gently at 4 streams so Rclone VFS stays responsive.
    /// - Drive API (`!use_local_mount`):
    ///   - Effective cap = `cap_override` (clamped to hard cap 48 single / 320 pool) or `recommended_meta_download_stream_cap(N, P)`.
    ///   - Auto (`configured == 0`): 1 account -> 16, 2..=10 -> min(N*6, 48), 11+ -> min(N*4, 96), bounded by effective cap.
    ///   - Manual (`configured > 0`): clamped to `[1, effective_cap]`.
    pub fn resolve_meta_download_streams(
        configured: usize,
        healthy_accounts: usize,
        distinct_projects: usize,
        cap_override: usize,
        use_local_mount: bool,
        pending_items: usize,
    ) -> usize {
        let base = if use_local_mount {
            if configured > 0 {
                configured.clamp(1, 16)
            } else {
                4
            }
        } else if configured > 0 {
            let hard = crate::gdrive::hard_meta_download_stream_cap(healthy_accounts);
            let cap = if cap_override > 0 {
                cap_override.clamp(1, hard)
            } else {
                crate::gdrive::recommended_meta_download_stream_cap(
                    healthy_accounts,
                    distinct_projects,
                )
            };
            configured.clamp(1, cap)
        } else {
            crate::gdrive::auto_meta_download_streams(
                healthy_accounts,
                distinct_projects,
                cap_override,
            )
        };
        base.max(1).min(pending_items.max(1))
    }

    /// Backwards-compatible wrapper assuming 1 project and recommended cap.
    pub fn resolve_meta_download_concurrency(
        configured: usize,
        healthy_accounts: usize,
        use_local_mount: bool,
        pending_items: usize,
    ) -> usize {
        Self::resolve_meta_download_streams(
            configured,
            healthy_accounts,
            1,
            0,
            use_local_mount,
            pending_items,
        )
    }

    /// Computes metadata upload streams (independent from download streams).
    /// Single writable account: auto 4 (recommended cap 6, hard cap 8).
    /// Multi-writable pool: auto 6-8 (recommended cap up to 12, hard cap 16).
    pub fn resolve_meta_upload_streams(
        configured: usize,
        writable_accounts: usize,
        cap_override: usize,
        pending_items: usize,
    ) -> usize {
        let base = if configured == 0 {
            crate::gdrive::auto_cloud_write_streams(writable_accounts, cap_override)
        } else {
            let hard = crate::gdrive::hard_cloud_write_stream_cap(writable_accounts);
            let cap = if cap_override > 0 {
                cap_override.clamp(1, hard)
            } else {
                crate::gdrive::recommended_cloud_write_stream_cap(writable_accounts)
            };
            configured.clamp(1, cap)
        };
        base.max(1).min(pending_items.max(1))
    }

    /// Backwards-compatible wrapper for upload streams using recommended cap.
    pub fn resolve_meta_upload_concurrency(
        configured: usize,
        writable_accounts: usize,
        pending_items: usize,
    ) -> usize {
        Self::resolve_meta_upload_streams(configured, writable_accounts, 0, pending_items)
    }

    /// Computes cloud write/mutation streams for dedupe & file-manager batch write operations.
    pub fn resolve_cloud_write_streams(
        configured: usize,
        writable_accounts: usize,
        allow_over_cap: bool,
    ) -> usize {
        let cap = if allow_over_cap {
            crate::gdrive::hard_cloud_write_stream_cap(writable_accounts)
        } else {
            crate::gdrive::recommended_cloud_write_stream_cap(writable_accounts)
        };
        if configured == 0 {
            crate::gdrive::auto_cloud_write_streams(writable_accounts, 0).min(cap)
        } else {
            configured.clamp(1, cap)
        }
    }
}

pub const WATCH_RENEW_WINDOW_MS: i64 = 24 * 3600 * 1000;

pub fn should_renew_watch_channel(drive: &DriveRecord, now_epoch_ms: i64) -> bool {
    !drive.watch_channel_id.is_empty()
        && drive
            .watch_expiration
            .is_some_and(|exp_ms| exp_ms.saturating_sub(now_epoch_ms) < WATCH_RENEW_WINDOW_MS)
}

/// Renews a single drive's Google Drive Watch channel if it is within the 24-hour renewal window.
/// Registers and persists the replacement channel BEFORE stopping the old one so transient
/// network/API errors never leave the drive without an active Push channel.
/// Returns `true` if the channel was renewed, `false` if skipped or failed.
pub async fn renew_drive_watch_channel(
    coord: &SyncCoordinator,
    drive_id: &str,
    public_url: &str,
    gd_webhook_path: &str,
    gd_webhook_secret: &str,
) -> bool {
    // Reload fresh drive state right before renewing so we use the latest
    // start_page_token and abort if the watch channel was stopped or
    // already renewed by an API call.
    let drive_id_owned = drive_id.to_string();
    let Ok(Some((fresh_drive, acc))) = coord
        .db
        .run_blocking(move |db| {
            let Some(fresh_drive) = db.get_drive(&drive_id_owned)? else {
                return Ok(None);
            };
            let watch_acc_id = fresh_drive.effective_watch_account_id().to_string();
            let Some(acc) = db.get_account(&watch_acc_id)? else {
                return Ok(None);
            };
            Ok(Some((fresh_drive, acc)))
        })
        .await
    else {
        return false;
    };
    let fresh_now_ms = chrono::Utc::now().timestamp() * 1000;
    if !should_renew_watch_channel(&fresh_drive, fresh_now_ms) {
        return false;
    }
    let old_channel_id = fresh_drive.watch_channel_id.clone();
    let old_resource_id = fresh_drive.watch_resource_id.clone();
    let cb = format!(
        "{}/{}",
        public_url.trim_end_matches('/'),
        gd_webhook_path.trim_start_matches('/')
    );
    // Register and persist the replacement channel BEFORE stopping the old one
    // so transient network/API errors never leave the drive without an active Push channel.
    if let Ok(reg) = coord
        .gdrive
        .register_watch_channel(
            &acc,
            &fresh_drive.drive_id,
            fresh_drive.is_team_drive,
            &fresh_drive.start_page_token,
            &cb,
            gd_webhook_secret,
        )
        .await
    {
        if let Err(e) = coord
            .db
            .update_drive_watch_channel(
                &fresh_drive.drive_id,
                &reg.channel_id,
                &reg.resource_id,
                Some(reg.expiration_ms),
            )
            .await
        {
            tracing::warn!(
                "Failed to persist renewed watch channel for drive {}: {}",
                fresh_drive.drive_id,
                e
            );
            return false;
        }
        if !old_channel_id.is_empty()
            && !old_resource_id.is_empty()
            && old_channel_id != reg.channel_id
        {
            let _ = coord
                .gdrive
                .stop_watch_channel(&acc, &old_channel_id, &old_resource_id)
                .await;
        }
        coord.emit_log(
            "SUCCESS",
            "WatchRenew",
            format!(
                "网盘 '{}' Webhook 通道已自动续期",
                fresh_drive.drive_name
            ),
        );
        return true;
    }
    false
}

/// Runs a single synchronous pass over all drives to renew any watch channel within 24h of expiry.
/// Returns the number of channels renewed.
pub async fn renew_expiring_watch_channels(coord: &SyncCoordinator) -> usize {
    let Ok(cfg) = coord.db.load_config() else {
        return 0;
    };
    if !cfg.server.public_url.starts_with("https://") {
        return 0;
    }
    let Ok(drives) = coord.db.list_drives().await else {
        return 0;
    };
    let now_epoch_ms = chrono::Utc::now().timestamp() * 1000;
    let mut renewed = 0usize;
    for d in drives {
        if should_renew_watch_channel(&d, now_epoch_ms)
            && renew_drive_watch_channel(
                coord,
                &d.drive_id,
                &cfg.server.public_url,
                &cfg.server.gd_webhook_path,
                &cfg.server.gd_webhook_secret,
            )
            .await
        {
            renewed += 1;
        }
    }
    renewed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_four_quadrant_monitor_scope_stripping() {
        let prefix = SyncCoordinator::normalize_monitor_prefix("pilipili", "/pilipili/连载动漫");
        assert_eq!(prefix, "/pilipili/连载动漫");
        assert_eq!(
            SyncCoordinator::strip_monitor_scope("/pilipili/连载动漫/凡人/S01E01.mkv", &prefix),
            Some("凡人/S01E01.mkv".to_string())
        );
        assert_eq!(
            SyncCoordinator::strip_monitor_scope("/pilipili/连载动漫2/S01E01.mkv", &prefix),
            None
        );
        assert_eq!(
            SyncCoordinator::strip_monitor_scope("/pilipili/剧场版/铃芽之旅.mkv", &prefix),
            None
        );
    }

    #[test]
    fn test_multi_folder_mapping_roots_and_mount_derivation() {
        let base = Path::new("/Media/strm/Anime");
        assert_eq!(
            SyncCoordinator::resolve_mapping_strm_root(base, "2026新番"),
            PathBuf::from("/Media/strm/Anime").join("2026新番")
        );
        assert_eq!(
            SyncCoordinator::resolve_mapping_strm_root(base, ""),
            PathBuf::from("/Media/strm/Anime")
        );

        let m = TaskFolderMapping {
            cloud_path: "/pilipili2/2026新番".into(),
            cloud_folder_id: "f1".into(),
            strm_sub_dir: "2026新番".into(),
            local_mount_path: String::new(),
        };
        let task = SyncTask {
            id: "t1".into(),
            name: "Anime".into(),
            enabled: true,
            drive_id: "d1".into(),
            cloud_monitor_path: "/".into(),
            cloud_monitor_folder_id: String::new(),
            local_mount_root: "/mnt/rclone/pilipili2".into(),
            strm_output_dir: "/Media/strm/Anime".into(),
            folder_mappings: vec![m.clone()],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: true,
            poll_interval_seconds: 300,
            full_sync_interval_hours: 0,
            num_threads: 4,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Local,
            cloud_link_type: CloudLinkType::Cd2,
            cloud_base_url: String::new(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 10,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: true,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: ".nfo".into(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: String::new(),
        };
        assert_eq!(
            SyncCoordinator::resolve_mapping_mount_root(&task, "pilipili2", &m),
            "/mnt/rclone/pilipili2/2026新番"
        );
    }

    #[test]
    fn test_parse_media_title_and_episode() {
        let (title, ep, fname) = parse_media_title_and_episode(
            "BanG.Dream!.YUME∞MITA (2026)/Season 1/BanG.Dream!.YUME∞MITA S01E13 1080p.WEB-DL.mkv",
        );
        assert_eq!(title, "BanG.Dream!.YUME∞MITA");
        assert_eq!(ep, "S01E13 · 1080p");
        assert_eq!(fname, "BanG.Dream!.YUME∞MITA S01E13 1080p.WEB-DL.mkv");

        let (t2, ep2, _) = parse_media_title_and_episode(
            "测试番剧 (2026)/Season 1/TestAnime S01E01 2160p.BDRip.mkv",
        );
        assert_eq!(t2, "测试番剧");
        assert_eq!(ep2, "S01E01 · 2160p");
    }

    #[test]
    fn test_coalesce_raw_changes_keeps_latest_state() {
        let mk_node = |id: &str, name: &str| CloudNode {
            id: id.into(),
            drive_id: "d1".into(),
            parent_id: "p1".into(),
            name: name.into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 100,
            md5_checksum: "abc".into(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        let raw = vec![
            // Uploaded then renamed -> keep renamed only
            DriveChangeEntry {
                file_id: "f1".into(),
                removed_or_trashed: false,
                node: Some(mk_node("f1", "ep1_tmp.mkv")),
            },
            // Uploaded then trashed -> keep removed_or_trashed=true only
            DriveChangeEntry {
                file_id: "f2".into(),
                removed_or_trashed: false,
                node: Some(mk_node("f2", "ep2_tmp.mkv")),
            },
            DriveChangeEntry {
                file_id: "f1".into(),
                removed_or_trashed: false,
                node: Some(mk_node("f1", "ep1_final.mkv")),
            },
            DriveChangeEntry {
                file_id: "f2".into(),
                removed_or_trashed: true,
                node: None,
            },
        ];
        let out = SyncCoordinator::coalesce_raw_changes(raw);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].file_id, "f1");
        assert!(!out[0].removed_or_trashed);
        assert_eq!(out[0].node.as_ref().unwrap().name, "ep1_final.mkv");
        assert_eq!(out[1].file_id, "f2");
        assert!(out[1].removed_or_trashed);
    }

    #[test]
    fn test_apply_window_changes_to_db_handles_create_rename_and_unresolved_delete() {
        let tmp_dir = std::env::temp_dir().join(format!("sf_win_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();

        let drive = DriveRecord {
            drive_id: "drv1".into(),
            account_id: "acc1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "pilipili2".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "100".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        db.blocking().upsert_drive(&drive).unwrap();
        let initial_nodes = vec![
            CloudNode {
                id: "sb".into(),
                drive_id: "drv1".into(),
                parent_id: "drv1".into(),
                name: "_strmflow_e2e_test".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "ep_old".into(),
                drive_id: "drv1".into(),
                parent_id: "sb".into(),
                name: "E01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 100,
                md5_checksum: "m1".into(),
                modified_time: 1,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ];
        db.blocking().replace_drive_tree(&drive, &initial_nodes).unwrap();

        // Simulate window changes: child before new parent folder + rename + delete of already-vanished node
        let window_changes = vec![
            DriveChangeEntry {
                file_id: "new_ep".into(),
                removed_or_trashed: false,
                node: Some(CloudNode {
                    id: "new_ep".into(),
                    drive_id: "drv1".into(),
                    parent_id: "new_dir".into(),
                    name: "E13.mkv".into(),
                    mime_type: "video/x-matroska".into(),
                    is_dir: false,
                    size: 200,
                    md5_checksum: "m2".into(),
                    modified_time: 2,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                }),
            },
            DriveChangeEntry {
                file_id: "new_dir".into(),
                removed_or_trashed: false,
                node: Some(CloudNode {
                    id: "new_dir".into(),
                    drive_id: "drv1".into(),
                    parent_id: "sb".into(),
                    name: "NewShow".into(),
                    mime_type: "application/vnd.google-apps.folder".into(),
                    is_dir: true,
                    size: 0,
                    md5_checksum: String::new(),
                    modified_time: 2,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                }),
            },
            DriveChangeEntry {
                file_id: "ep_old".into(),
                removed_or_trashed: false,
                node: Some(CloudNode {
                    id: "ep_old".into(),
                    drive_id: "drv1".into(),
                    parent_id: "sb".into(),
                    name: "E01_2160p.mkv".into(),
                    mime_type: "video/x-matroska".into(),
                    is_dir: false,
                    size: 100,
                    md5_checksum: "m1".into(),
                    modified_time: 3,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                }),
            },
            DriveChangeEntry {
                file_id: "vanished_before_list".into(),
                removed_or_trashed: true,
                node: None,
            },
        ];

        let bdb = db.blocking();
        let (hints, paths, unresolved_del) = SyncCoordinator::apply_window_changes_to_db(
            &bdb,
            "drv1",
            window_changes,
            Some("tok_after_window"),
        )
        .unwrap();
        assert!(unresolved_del);
        assert_eq!(
            bdb.resolve_node_path("new_ep").unwrap().as_deref(),
            Some("/pilipili2/_strmflow_e2e_test/NewShow/E13.mkv")
        );
        assert_eq!(
            bdb.resolve_node_path("ep_old").unwrap().as_deref(),
            Some("/pilipili2/_strmflow_e2e_test/E01_2160p.mkv")
        );
        assert!(paths.iter().any(|p| p == "/pilipili2/_strmflow_e2e_test/E01.mkv"));
        assert!(hints
            .iter()
            .any(|h| h.path == "/pilipili2/_strmflow_e2e_test/NewShow" && h.is_dir && !h.is_deleted));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_select_affected_tasks_for_window_changes_scopes_precisely() {
        let mk_task = |id: &str, cloud_path: &str| SyncTask {
            id: id.into(),
            name: id.into(),
            enabled: true,
            drive_id: "drv1".into(),
            cloud_monitor_path: cloud_path.into(),
            cloud_monitor_folder_id: String::new(),
            local_mount_root: "/mnt".into(),
            strm_output_dir: "/strm".into(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: true,
            poll_interval_seconds: 300,
            full_sync_interval_hours: 0,
            num_threads: 4,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Local,
            cloud_link_type: CloudLinkType::Cd2,
            cloud_base_url: String::new(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 10,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: true,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: ".nfo".into(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: String::new(),
        };
        let tasks = vec![
            mk_task("anime", "/pilipili2/pilipili/动漫"),
            mk_task("sandbox", "/pilipili2/_strmflow_e2e_test"),
        ];

        let affected = SyncCoordinator::select_affected_tasks_for_window_changes(
            &tasks,
            "pilipili2",
            &["/pilipili2/_strmflow_e2e_test/Show/E01.mkv".to_string()],
            false,
        );
        assert_eq!(affected.len(), 1);
        assert_eq!(affected[0].id, "sandbox");

        let affected_all = SyncCoordinator::select_affected_tasks_for_window_changes(
            &tasks,
            "pilipili2",
            &[],
            true,
        );
        assert_eq!(affected_all.len(), 2);
    }

    #[tokio::test]
    async fn test_reconcile_drive_duplicates_all_edge_cases_and_policies() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_dedupe_test_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

        let acc = GoogleAccount {
            id: "acc_ro".into(),
            name: "ReadOnlyTest".into(),
            email: "ro@test.local".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            created_at: Utc::now(),
        };
        db.upsert_account(&acc).await.unwrap();

        let drive = DriveRecord {
            drive_id: "drv1".into(),
            account_id: "acc_ro".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "pilipili2".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "100".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        db.upsert_drive(&drive).await.unwrap();

        let mk_dir = |id: &str, pid: &str, name: &str, mt: i64| CloudNode {
            id: id.into(),
            drive_id: "drv1".into(),
            parent_id: pid.into(),
            name: name.into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: mt,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        let mk_file = |id: &str, pid: &str, name: &str, size: i64, md5: &str, mt: i64| CloudNode {
            id: id.into(),
            drive_id: "drv1".into(),
            parent_id: pid.into(),
            name: name.into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size,
            md5_checksum: md5.into(),
            modified_time: mt,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        let gdoc = CloudNode {
            id: "gdoc1".into(),
            drive_id: "drv1".into(),
            parent_id: "scope".into(),
            name: "Notes".into(),
            mime_type: "application/vnd.google-apps.document".into(),
            is_dir: false,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };

        let nodes = vec![
            mk_dir("scope", "drv1", "_dedupe_test", 10),
            // Nested duplicate Show -> duplicate Season 1
            mk_dir("show_a", "scope", "TestShow", 10),
            mk_dir("show_b", "scope", "TestShow", 20),
            mk_dir("s1_a", "show_a", "Season 1", 10),
            mk_dir("s1_b", "show_b", "Season 1", 20),
            // Identical file split across two Season 1 folders
            mk_file("e01_a", "s1_a", "E01.mkv", 1000, "md5_e01", 10),
            mk_file("e01_b", "s1_b", "E01.mkv", 1000, "md5_e01", 20),
            // Same filename, DIFFERENT size (1000 vs 400)
            mk_file("e02_big", "s1_a", "E02.mkv", 1000, "md5_big", 10),
            mk_file("e02_small", "s1_b", "E02.mkv", 400, "md5_small", 25),
            // Same filename, one normal + one 0-byte placeholder
            mk_file("e03_ok", "s1_a", "E03.mkv", 500, "md5_e03", 10),
            mk_file("e03_zero", "s1_b", "E03.mkv", 0, "", 30),
            // Standalone 0-byte file
            mk_file("zero_alone", "scope", "broken.tmp", 0, "", 10),
            // Google Doc (0-byte virtual file — MUST be spared!)
            gdoc,
            // Nested empty dirs (must be cleaned bottom-up)
            mk_dir("empty_outer", "scope", "EmptyOuter", 10),
            mk_dir("empty_inner", "empty_outer", "EmptyInner", 10),
            // Outside scope duplicate (must NOT be touched when scoped to /_dedupe_test)
            mk_dir("outside_a", "drv1", "OtherShow", 10),
            mk_dir("outside_b", "drv1", "OtherShow", 20),
        ];
        db.replace_drive_tree(&drive, &nodes).await.unwrap();

        // 1. Live mode MUST fail loudly when account has read_only_lock = true
        let live_err = coord
            .reconcile_drive_duplicates(
                "drv1",
                &DriveDedupeOptions {
                    dry_run: false,
                    path_prefix: "/_dedupe_test".into(),
                    ..Default::default()
                },
            )
            .await;
        assert!(live_err.is_err());

        // 2. Dry-Run with KeepLargest
        let rep_keep = coord
            .reconcile_drive_duplicates(
                "drv1",
                &DriveDedupeOptions {
                    dry_run: true,
                    path_prefix: "/_dedupe_test".into(),
                    size_mismatch_policy: SizeMismatchPolicy::KeepLargest,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(rep_keep.dirs_merged, 2); // TestShow + cascaded Season 1
        assert_eq!(rep_keep.duplicate_dirs_trashed, 2);
        assert_eq!(rep_keep.identical_files_trashed, 1); // E01 duplicate
        assert_eq!(rep_keep.mismatch_files_trashed, 1); // E02 small
        assert_eq!(rep_keep.zero_byte_files_trashed, 2); // E03_zero + zero_alone (NOT gdoc1!)
        assert_eq!(rep_keep.empty_dirs_trashed, 2); // EmptyInner + EmptyOuter (NOT scope!)
        assert_eq!(rep_keep.remaining_duplicate_groups, 0);

        // 3. Dry-Run with RenameKeepAll
        let rep_ren = coord
            .reconcile_drive_duplicates(
                "drv1",
                &DriveDedupeOptions {
                    dry_run: true,
                    path_prefix: "/_dedupe_test".into(),
                    size_mismatch_policy: SizeMismatchPolicy::RenameKeepAll,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(rep_ren.mismatch_files_trashed, 0);
        assert_eq!(rep_ren.mismatch_files_renamed, 1);
        assert_eq!(rep_ren.remaining_duplicate_groups, 0);

        // 4. Dry-Run with Skip
        let rep_skip = coord
            .reconcile_drive_duplicates(
                "drv1",
                &DriveDedupeOptions {
                    dry_run: true,
                    path_prefix: "/_dedupe_test".into(),
                    size_mismatch_policy: SizeMismatchPolicy::Skip,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(rep_skip.mismatch_files_trashed, 0);
        assert_eq!(rep_skip.mismatch_groups_skipped, 1);
        assert_eq!(rep_skip.remaining_duplicate_groups, 1);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_dedupe_deterministic_primary_tiebreak_and_empty_dir_layer_order() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_dedupe_order_test_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

        let drive = DriveRecord {
            drive_id: "drv_ord".into(),
            account_id: "acc".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "OrderDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        let mk_dir = |id: &str, pid: &str, name: &str, mt: i64| CloudNode {
            id: id.into(),
            drive_id: "drv_ord".into(),
            parent_id: pid.into(),
            name: name.into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: mt,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        let mk_file = |id: &str, pid: &str, name: &str| CloudNode {
            id: id.into(),
            drive_id: "drv_ord".into(),
            parent_id: pid.into(),
            name: name.into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024,
            md5_checksum: "abc".into(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };

        let nodes = vec![
            mk_dir("drv_ord", "", "OrderDrive", 0),
            // Tie-break 1: child_count wins (g1_b has 2 children vs g1_a has 1 child even though g1_a is newer)
            mk_dir("g1_a", "drv_ord", "GroupCount", 100),
            mk_dir("g1_b", "drv_ord", "GroupCount", 50),
            mk_file("f1", "g1_a", "a.mkv"),
            mk_file("f2", "g1_b", "b1.mkv"),
            mk_file("f3", "g1_b", "b2.mkv"),
            // Tie-break 2: equal child_count (1 each) -> newer modified_time wins (g2_new)
            mk_dir("g2_old", "drv_ord", "GroupMtime", 10),
            mk_dir("g2_new", "drv_ord", "GroupMtime", 99),
            mk_file("f4", "g2_old", "x.mkv"),
            mk_file("f5", "g2_new", "y.mkv"),
            // Tie-break 3: equal child_count (1 each) & modified_time (50) -> smaller id wins (g3_a)
            mk_dir("g3_b", "drv_ord", "GroupId", 50),
            mk_dir("g3_a", "drv_ord", "GroupId", 50),
            mk_file("f6", "g3_b", "p.mkv"),
            mk_file("f7", "g3_a", "q.mkv"),
            // Bottom-up empty dir layer ordering: depth desc, path asc
            mk_dir("eb", "drv_ord", "EmptyB", 10),
            mk_dir("ea", "drv_ord", "EmptyA", 10),
            mk_dir("eb_sub", "eb", "SubZ", 10),
            mk_dir("ea_sub", "ea", "SubA", 10),
        ];

        let opts = DriveDedupeOptions {
            dry_run: true,
            ..Default::default()
        };
        let (rep, _hints) = coord
            .execute_dedupe_on_nodes(
                &drive,
                Arc::new(Vec::new()),
                String::new(),
                PoolScheduleStrategy::RoundRobin,
                0,
                Arc::new(Vec::new()),
                String::new(),
                PoolScheduleStrategy::RoundRobin,
                0,
                1,
                nodes,
                &opts,
                None,
                None,
            )
            .await
            .unwrap();

        let merged_primaries: Vec<(&str, &str)> = rep
            .actions
            .iter()
            .filter(|a| a.kind == "merge_dir")
            .map(|a| (a.path.as_str(), a.node_id.as_str()))
            .collect();
        assert_eq!(
            merged_primaries,
            vec![
                ("/OrderDrive/GroupCount", "g1_b"),
                ("/OrderDrive/GroupId", "g3_a"),
                ("/OrderDrive/GroupMtime", "g2_new"),
            ]
        );

        let empty_order: Vec<&str> = rep
            .actions
            .iter()
            .filter(|a| a.kind == "trash_empty_dir")
            .map(|a| a.path.as_str())
            .collect();
        assert_eq!(
            empty_order,
            vec![
                "/OrderDrive/EmptyA/SubA",
                "/OrderDrive/EmptyB/SubZ",
                "/OrderDrive/EmptyA",
                "/OrderDrive/EmptyB",
            ]
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_resolve_path_cached_matches_resolve_path_in_map_on_cycles_and_deep_chains() {
        let mk_node = |id: &str, pid: &str, name: &str, is_dir: bool| CloudNode {
            id: id.into(),
            drive_id: "drv_path".into(),
            parent_id: pid.into(),
            name: name.into(),
            mime_type: if is_dir {
                "application/vnd.google-apps.folder".into()
            } else {
                "video/x-matroska".into()
            },
            is_dir,
            size: if is_dir { 0 } else { 1024 },
            md5_checksum: String::new(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };

        // 1. Cycle parity: A <-> B, C -> A, and files under A and B
        let mut cycle_nodes: HashMap<String, CloudNode> = HashMap::new();
        for n in [
            mk_node("A", "B", "A", true),
            mk_node("B", "A", "B", true),
            mk_node("C", "A", "C", true),
            mk_node("F_A", "A", "ep1.mkv", false),
            mk_node("F_B", "B", "ep2.mkv", false),
        ] {
            cycle_nodes.insert(n.id.clone(), n);
        }
        let mut cycle_cache: HashMap<String, (String, usize)> = HashMap::new();
        for id in ["A", "B", "C", "A", "B"] {
            let cached =
                SyncCoordinator::resolve_path_cached(&cycle_nodes, &mut cycle_cache, id);
            let direct = SyncCoordinator::resolve_path_in_map(&cycle_nodes, id);
            assert_eq!(cached, direct, "cycle mismatch for node {}", id);
        }
        assert!(
            cycle_cache.is_empty(),
            "cycle fallback must not poison path_cache: {:?}",
            cycle_cache
        );
        for fid in ["F_A", "F_B"] {
            let cached = SyncCoordinator::resolve_node_path_with_dir_cache(
                &cycle_nodes,
                &mut cycle_cache,
                &cycle_nodes[fid],
            );
            let direct = SyncCoordinator::resolve_path_in_map(&cycle_nodes, fid);
            assert_eq!(cached, direct, "cycle file mismatch for node {}", fid);
        }

        // 2. 66-deep acyclic chain: n0 (root) -> n1 -> ... -> n65, plus files at depth 64/66
        let mut deep_nodes: HashMap<String, CloudNode> = HashMap::new();
        for i in 0..66 {
            let id = format!("n{}", i);
            let pid = if i == 0 {
                String::new()
            } else {
                format!("n{}", i - 1)
            };
            deep_nodes.insert(id.clone(), mk_node(&id, &pid, &id, true));
        }
        let f63 = mk_node("f63", "n63", "deep64.mkv", false);
        let f65 = mk_node("f65", "n65", "deep66.mkv", false);
        deep_nodes.insert(f63.id.clone(), f63.clone());
        deep_nodes.insert(f65.id.clone(), f65.clone());

        // 2a. Cold cache, deepest-first (must not poison n2..n63 with truncated paths)
        let mut cold_cache: HashMap<String, (String, usize)> = HashMap::new();
        for id in ["n65", "n64", "n2", "n1", "n0", "n63"] {
            let cached = SyncCoordinator::resolve_path_cached(&deep_nodes, &mut cold_cache, id);
            let direct = SyncCoordinator::resolve_path_in_map(&deep_nodes, id);
            assert_eq!(cached, direct, "cold deep-chain mismatch for {}", id);
        }
        assert_eq!(
            cold_cache.get("n2"),
            Some(&("/n0/n1/n2".to_string(), 3)),
            "n2 must retain full root-anchored path"
        );
        assert!(!cold_cache.contains_key("n64"));
        assert!(!cold_cache.contains_key("n65"));
        for i in 0..66 {
            let id = format!("n{}", i);
            let cached = SyncCoordinator::resolve_path_cached(&deep_nodes, &mut cold_cache, &id);
            let direct = SyncCoordinator::resolve_path_in_map(&deep_nodes, &id);
            assert_eq!(cached, direct, "cold full sweep mismatch for {}", id);
        }
        for file_node in [&f63, &f65] {
            let cached = SyncCoordinator::resolve_node_path_with_dir_cache(
                &deep_nodes,
                &mut cold_cache,
                file_node,
            );
            let direct = SyncCoordinator::resolve_path_in_map(&deep_nodes, &file_node.id);
            assert_eq!(
                cached, direct,
                "depth-64+ file mismatch for {}",
                file_node.id
            );
            assert_eq!(cached.1, 64);
        }

        // 2b. Warm cache, shallow-first (base.1 + chain.len() > 64 fallback path)
        let mut warm_cache: HashMap<String, (String, usize)> = HashMap::new();
        for i in 0..66 {
            let id = format!("n{}", i);
            let cached = SyncCoordinator::resolve_path_cached(&deep_nodes, &mut warm_cache, &id);
            let direct = SyncCoordinator::resolve_path_in_map(&deep_nodes, &id);
            assert_eq!(cached, direct, "warm shallow-first mismatch for {}", id);
        }
        for file_node in [&f63, &f65] {
            let cached = SyncCoordinator::resolve_node_path_with_dir_cache(
                &deep_nodes,
                &mut warm_cache,
                file_node,
            );
            let direct = SyncCoordinator::resolve_path_in_map(&deep_nodes, &file_node.id);
            assert_eq!(
                cached, direct,
                "warm depth-64+ file mismatch for {}",
                file_node.id
            );
            assert_eq!(cached.1, 64);
        }
    }

    #[tokio::test]
    async fn test_dedupe_large_tree_50k_nodes_500_dup_groups_linear_scaling() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_dedupe_bench_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

        let drive = DriveRecord {
            drive_id: "drv_bench".into(),
            account_id: "acc".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "BenchDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };

        let build_synthetic_tree = |dup_groups: usize, total_target_nodes: usize| -> Vec<CloudNode> {
            let mut nodes = Vec::with_capacity(total_target_nodes + 16);
            nodes.push(CloudNode {
                id: "drv_bench".into(),
                drive_id: "drv_bench".into(),
                parent_id: String::new(),
                name: "BenchDrive".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 0,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            });

            // Duplicate directory groups (each has 2 duplicate show dirs + nested duplicate Season 1)
            for g in 0..dup_groups {
                let show_a = format!("show_{}_a", g);
                let show_b = format!("show_{}_b", g);
                let s1_a = format!("s1_{}_a", g);
                let s1_b = format!("s1_{}_b", g);
                for (id, pid, name, mt) in [
                    (&show_a, "drv_bench", format!("Show_{:04}", g), 10i64),
                    (&show_b, "drv_bench", format!("Show_{:04}", g), 20i64),
                    (&s1_a, show_a.as_str(), "Season 1".to_string(), 10i64),
                    (&s1_b, show_b.as_str(), "Season 1".to_string(), 20i64),
                ] {
                    nodes.push(CloudNode {
                        id: id.clone(),
                        drive_id: "drv_bench".into(),
                        parent_id: pid.into(),
                        name,
                        mime_type: "application/vnd.google-apps.folder".into(),
                        is_dir: true,
                        size: 0,
                        md5_checksum: String::new(),
                        modified_time: mt,
                        shortcut_target_id: String::new(),
                        shortcut_target_mime: String::new(),
                        trashed: false,
                    });
                }
                // One unique file in each Season 1
                nodes.push(CloudNode {
                    id: format!("f_{}_a", g),
                    drive_id: "drv_bench".into(),
                    parent_id: s1_a,
                    name: "E01.mkv".into(),
                    mime_type: "video/x-matroska".into(),
                    is_dir: false,
                    size: 1024,
                    md5_checksum: "m1".into(),
                    modified_time: 10,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                });
                nodes.push(CloudNode {
                    id: format!("f_{}_b", g),
                    drive_id: "drv_bench".into(),
                    parent_id: s1_b,
                    name: "E02.mkv".into(),
                    mime_type: "video/x-matroska".into(),
                    is_dir: false,
                    size: 1024,
                    md5_checksum: "m2".into(),
                    modified_time: 20,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                });
            }

            // Nested empty folder chains (depth 3 each)
            let empty_chains = dup_groups / 2;
            for e in 0..empty_chains {
                let d1 = format!("emp1_{}", e);
                let d2 = format!("emp2_{}", e);
                let d3 = format!("emp3_{}", e);
                for (id, pid, name) in [
                    (&d1, "drv_bench", format!("EmptyRoot_{:04}", e)),
                    (&d2, d1.as_str(), "EmptyMid".to_string()),
                    (&d3, d2.as_str(), "EmptyLeaf".to_string()),
                ] {
                    nodes.push(CloudNode {
                        id: id.clone(),
                        drive_id: "drv_bench".into(),
                        parent_id: pid.into(),
                        name,
                        mime_type: "application/vnd.google-apps.folder".into(),
                        is_dir: true,
                        size: 0,
                        md5_checksum: String::new(),
                        modified_time: 10,
                        shortcut_target_id: String::new(),
                        shortcut_target_mime: String::new(),
                        trashed: false,
                    });
                }
            }

            // Fill remaining nodes with regular media files across healthy folders
            let mut idx = 0usize;
            while nodes.len() < total_target_nodes {
                let bucket = format!("lib_dir_{}", idx / 50);
                if idx.is_multiple_of(50) {
                    nodes.push(CloudNode {
                        id: bucket.clone(),
                        drive_id: "drv_bench".into(),
                        parent_id: "drv_bench".into(),
                        name: format!("Library_{:05}", idx / 50),
                        mime_type: "application/vnd.google-apps.folder".into(),
                        is_dir: true,
                        size: 0,
                        md5_checksum: String::new(),
                        modified_time: 10,
                        shortcut_target_id: String::new(),
                        shortcut_target_mime: String::new(),
                        trashed: false,
                    });
                }
                nodes.push(CloudNode {
                    id: format!("media_{}", idx),
                    drive_id: "drv_bench".into(),
                    parent_id: bucket,
                    name: format!("Episode_{:05}.mkv", idx),
                    mime_type: "video/x-matroska".into(),
                    is_dir: false,
                    size: 4096,
                    md5_checksum: "ok".into(),
                    modified_time: 10,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                });
                idx += 1;
            }
            nodes
        };

        let opts = DriveDedupeOptions {
            dry_run: true,
            ..Default::default()
        };

        // 10k nodes with 100 duplicate show groups (= 200 merged groups including cascaded Season 1)
        let nodes_10k = build_synthetic_tree(100, 10_000);
        let (rep_10k, _) = coord
            .execute_dedupe_on_nodes(
                &drive,
                Arc::new(Vec::new()),
                String::new(),
                PoolScheduleStrategy::RoundRobin,
                0,
                Arc::new(Vec::new()),
                String::new(),
                PoolScheduleStrategy::RoundRobin,
                0,
                1,
                nodes_10k,
                &opts,
                None,
                None,
            )
            .await
            .unwrap();
        assert_eq!(rep_10k.dirs_merged, 200);
        assert_eq!(rep_10k.empty_dirs_trashed, 150);
        assert_eq!(rep_10k.remaining_duplicate_groups, 0);

        // 50k nodes with 500 duplicate show groups (= 1,000 merged groups including cascaded Season 1)
        let nodes_50k = build_synthetic_tree(500, 50_000);
        let (rep_50k, _) = coord
            .execute_dedupe_on_nodes(
                &drive,
                Arc::new(Vec::new()),
                String::new(),
                PoolScheduleStrategy::RoundRobin,
                0,
                Arc::new(Vec::new()),
                String::new(),
                PoolScheduleStrategy::RoundRobin,
                0,
                1,
                nodes_50k,
                &opts,
                None,
                None,
            )
            .await
            .unwrap();
        assert_eq!(rep_50k.dirs_merged, 1000);
        assert_eq!(rep_50k.duplicate_dirs_trashed, 1000);
        assert_eq!(rep_50k.empty_dirs_trashed, 750);
        assert_eq!(rep_50k.remaining_duplicate_groups, 0);
        // Linear indexed implementation finishes 50k nodes + 1,000 merged groups in well under 5s even in debug mode
        assert!(
            rep_50k.duration_ms < 5_000,
            "50k-node dedupe dry-run took too long: {} ms (10k took {} ms)",
            rep_50k.duration_ms,
            rep_10k.duration_ms
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_circuit_breaker_daily_deletes_vs_real_wipeout() {
        // 1. Deleting 9 or 12 episodes in a 40-file sandbox must NOT trigger
        assert!(SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 9, 0, 40).is_none());
        assert!(SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 12, 0, 40).is_none());

        // 2. Deleting a 24-episode anime in a 150-file library must NOT trigger (< 50 ratio floor)
        assert!(SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 24, 0, 150).is_none());

        // 3. Moving/renaming a 300-episode show (+300 / -300, net=0) must NOT trigger
        assert!(SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 300, 300, 500).is_none());

        // 4. Genuine large wipeout: net 80 / 300 = 26.7% (> 15% and >= 50 floor and >= 100 base) MUST trigger
        assert!(SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 80, 0, 300).is_some());

        // 5. Exceeding absolute max_delete_count (201 > 200) MUST trigger
        assert!(SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 201, 0, 5000).is_some());

        // 6. 100% library wipeout on a 40-file library (40/40) MUST trigger
        assert!(SyncCoordinator::should_trigger_circuit_breaker(true, 200, 0.15, 40, 0, 40).is_some());

        // 7. Disabled circuit breaker never triggers
        assert!(SyncCoordinator::should_trigger_circuit_breaker(false, 200, 0.15, 500, 0, 500).is_none());
    }

    #[test]
    fn test_slash_in_drive_node_name_sanitized_like_rclone() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_slash_test_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let drive = DriveRecord {
            drive_id: "drv1".into(),
            account_id: "acc1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "pilipili2".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "10".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        let bdb = db.blocking();
        bdb.upsert_drive(&drive).unwrap();
        let nodes = vec![
            CloudNode {
                id: "show1".into(),
                drive_id: "drv1".into(),
                parent_id: "drv1".into(),
                name: "《星球大战：愿景》/第九位绝地武士 (2026)".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "ep1".into(),
                drive_id: "drv1".into(),
                parent_id: "show1".into(),
                name: "《星球大战：愿景》/第九位绝地武士 S01E01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1000,
                md5_checksum: "m1".into(),
                modified_time: 1,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ];
        bdb.replace_drive_tree(&drive, &nodes).unwrap();

        let p = bdb.resolve_node_path("ep1").unwrap().unwrap();
        assert_eq!(
            p,
            "/pilipili2/《星球大战：愿景》／第九位绝地武士 (2026)/《星球大战：愿景》／第九位绝地武士 S01E01.mkv"
        );

        let sub = bdb.list_subtree_files_with_rel_path("drv1", "drv1").unwrap();
        let (_, rel) = sub.iter().find(|(n, _)| n.id == "ep1").unwrap();
        assert_eq!(
            rel,
            "《星球大战：愿景》／第九位绝地武士 (2026)/《星球大战：愿景》／第九位绝地武士 S01E01.mkv"
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_full_tree_detects_duplicate_dir_and_file_conflicts_skip_vs_force() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_dup_guard_test_{}",
            Uuid::new_v4().simple()
        ));
        let strm_dir = tmp_dir.join("strm");
        let mount_dir = tmp_dir.join("mount");
        std::fs::create_dir_all(&strm_dir).unwrap();
        std::fs::create_dir_all(&mount_dir).unwrap();

        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

        let acc = GoogleAccount {
            id: "acc1".into(),
            name: "TestAcc".into(),
            email: "test@local".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        };
        db.upsert_account(&acc).await.unwrap();

        let drive = DriveRecord {
            drive_id: "drv1".into(),
            account_id: "acc1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "pilipili2".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "100".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        db.upsert_drive(&drive).await.unwrap();

        let mk_dir = |id: &str, pid: &str, name: &str| CloudNode {
            id: id.into(),
            drive_id: "drv1".into(),
            parent_id: pid.into(),
            name: name.into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        let mk_vid = |id: &str, pid: &str, name: &str| CloudNode {
            id: id.into(),
            drive_id: "drv1".into(),
            parent_id: pid.into(),
            name: name.into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 20 * 1024 * 1024,
            md5_checksum: format!("md5_{}", id),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };

        let nodes = vec![
            mk_dir("anime", "drv1", "动漫"),
            // Case A: Duplicate Season 1 folders (3 siblings, one has ep01 & ep02)
            mk_dir("show_dup", "anime", "魔剑谭"),
            mk_dir("s1_a", "show_dup", "Season 1"),
            mk_dir("s1_b", "show_dup", "Season 1"),
            mk_dir("s1_c", "show_dup", "Season 1"),
            mk_vid("ep_existing", "s1_a", "E01.mkv"), // already exists locally -> must NOT be deleted or skipped as new conflict
            mk_vid("ep_new_dupdir", "s1_a", "E02.mkv"), // missing locally -> duplicate_dir conflict (count 3)
            // Case B: Normal folder with duplicate sibling file + normal file
            mk_dir("show_ok", "anime", "正常番剧"),
            mk_vid("dup_file_1", "show_ok", "E05.mkv"),
            mk_vid("dup_file_2", "show_ok", "E05.mkv"),
            mk_vid("normal_ep", "show_ok", "E06.mkv"),
        ];
        db.replace_drive_tree(&drive, &nodes).await.unwrap();

        // Pre-create E01.strm locally to prove existing STRM is preserved & not orphan-deleted
        let existing_strm = strm_dir.join("魔剑谭").join("Season 1").join("E01.strm");
        std::fs::create_dir_all(existing_strm.parent().unwrap()).unwrap();
        std::fs::write(&existing_strm, "/mnt/魔剑谭/Season 1/E01.mkv").unwrap();

        let task = SyncTask {
            id: "task1".into(),
            name: "DupGuardTask".into(),
            enabled: true,
            drive_id: "drv1".into(),
            cloud_monitor_path: "/pilipili2/动漫".into(),
            cloud_monitor_folder_id: "anime".into(),
            local_mount_root: mount_dir.to_string_lossy().to_string(),
            strm_output_dir: strm_dir.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 300,
            full_sync_interval_hours: 0,
            num_threads: 4,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Local,
            cloud_link_type: CloudLinkType::Cd2,
            cloud_base_url: String::new(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 10,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: false,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: ".nfo".into(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_task(&task).await.unwrap();

        // 1. Default Skip policy: E06 created, E02 (duplicate_dir=3) & E05 (duplicate_file=2) skipped, E01 kept
        let rep_skip = coord
            .run_task_full_sync_locked(
                "task1",
                SyncTriggerMode::FullTree,
                false,
                false,
                DuplicateStrmPolicy::Skip,
                Some("TreeRebuildReconcile"),
                false,
            )
            .await
            .unwrap();
        assert_eq!(rep_skip.strm_created, 1);
        assert_eq!(rep_skip.strm_deleted, 0);
        assert_eq!(rep_skip.duplicate_conflicts_skipped, 2);
        assert_eq!(rep_skip.duplicate_conflicts.len(), 2);
        assert!(rep_skip.duplicate_conflicts.iter().any(|c| {
            c.rel_path == "魔剑谭/Season 1/E02.mkv"
                && c.conflict_kind == "duplicate_dir"
                && c.conflict_target == "魔剑谭/Season 1"
                && c.duplicate_count == 3
                && c.skipped
        }));
        assert!(rep_skip.duplicate_conflicts.iter().any(|c| {
            c.rel_path == "正常番剧/E05.mkv"
                && c.conflict_kind == "duplicate_file"
                && c.conflict_target == "正常番剧/E05.mkv"
                && c.duplicate_count == 2
                && c.skipped
        }));
        assert!(existing_strm.exists());
        assert!(strm_dir.join("正常番剧").join("E06.strm").exists());
        assert!(!strm_dir.join("魔剑谭").join("Season 1").join("E02.strm").exists());
        assert!(!strm_dir.join("正常番剧").join("E05.strm").exists());

        // 2. ForceGenerate policy: E02 & E05 are now generated and recorded with skipped=false
        let rep_force = coord
            .run_task_full_sync_locked(
                "task1",
                SyncTriggerMode::FullTree,
                false,
                false,
                DuplicateStrmPolicy::ForceGenerate,
                Some("TreeRebuildReconcile"),
                false,
            )
            .await
            .unwrap();
        assert_eq!(rep_force.strm_created, 2);
        assert_eq!(rep_force.strm_deleted, 0);
        assert_eq!(rep_force.duplicate_conflicts_skipped, 0);
        assert_eq!(rep_force.duplicate_conflicts.len(), 2);
        assert!(rep_force.duplicate_conflicts.iter().all(|c| !c.skipped));
        assert!(strm_dir.join("魔剑谭").join("Season 1").join("E02.strm").exists());
        assert!(strm_dir.join("正常番剧").join("E05.strm").exists());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_job_control_pause_resume_and_cancel_wakes_immediately() {
        let ctrl = Arc::new(JobControl::new());
        assert!(!ctrl.is_paused());
        assert!(!ctrl.is_cancelled());
        assert!(!ctrl.wait_if_paused_or_cancelled().await);

        // 1. Pause parks waiter until resume() wakes it with false
        ctrl.pause();
        assert!(ctrl.is_paused());
        let c1 = ctrl.clone();
        let waiter = tokio::spawn(async move { c1.wait_if_paused_or_cancelled().await });
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(!waiter.is_finished());
        ctrl.resume();
        let res = tokio::time::timeout(Duration::from_secs(1), waiter)
            .await
            .unwrap()
            .unwrap();
        assert!(!res);

        // 2. Cancel wakes a paused waiter immediately with true
        ctrl.pause();
        let c2 = ctrl.clone();
        let waiter2 = tokio::spawn(async move { c2.wait_if_paused_or_cancelled().await });
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(!waiter2.is_finished());
        ctrl.cancel();
        let res2 = tokio::time::timeout(Duration::from_secs(1), waiter2)
            .await
            .unwrap()
            .unwrap();
        assert!(res2);
        assert!(ctrl.is_cancelled());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn test_job_control_pause_resume_race_no_deadlock() {
        let ctrl = Arc::new(JobControl::new());

        // Single waiter racing pause -> wait -> resume with zero sleep
        for _ in 0..500 {
            ctrl.pause();
            let c = ctrl.clone();
            let waiter = tokio::spawn(async move { c.wait_if_paused_or_cancelled().await });
            ctrl.resume();
            let res = tokio::time::timeout(Duration::from_secs(2), waiter)
                .await
                .expect("single waiter deadlocked on pause/resume race")
                .unwrap();
            assert!(!res);
        }

        // Multiple concurrent waiters racing pause -> wait -> resume with zero sleep
        for _ in 0..250 {
            ctrl.pause();
            let waiters: Vec<_> = (0..6)
                .map(|_| {
                    let c = ctrl.clone();
                    tokio::spawn(async move { c.wait_if_paused_or_cancelled().await })
                })
                .collect();
            ctrl.resume();
            for waiter in waiters {
                let res = tokio::time::timeout(Duration::from_secs(2), waiter)
                    .await
                    .expect("concurrent waiter deadlocked on pause/resume race")
                    .unwrap();
                assert!(!res);
            }
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn test_job_control_pause_cancel_race_no_deadlock() {
        // Single waiter racing pause -> wait -> cancel with zero sleep
        for _ in 0..500 {
            let ctrl = Arc::new(JobControl::new());
            ctrl.pause();
            let c = ctrl.clone();
            let waiter = tokio::spawn(async move { c.wait_if_paused_or_cancelled().await });
            ctrl.cancel();
            let res = tokio::time::timeout(Duration::from_secs(2), waiter)
                .await
                .expect("single waiter deadlocked on pause/cancel race")
                .unwrap();
            assert!(res);
            assert!(ctrl.is_cancelled());
        }

        // Multiple concurrent waiters racing pause -> wait -> cancel with zero sleep
        for _ in 0..250 {
            let ctrl = Arc::new(JobControl::new());
            ctrl.pause();
            let waiters: Vec<_> = (0..6)
                .map(|_| {
                    let c = ctrl.clone();
                    tokio::spawn(async move { c.wait_if_paused_or_cancelled().await })
                })
                .collect();
            ctrl.cancel();
            for waiter in waiters {
                let res = tokio::time::timeout(Duration::from_secs(2), waiter)
                    .await
                    .expect("concurrent waiter deadlocked on pause/cancel race")
                    .unwrap();
                assert!(res);
            }
            assert!(ctrl.is_cancelled());
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn test_job_control_rapid_pause_resume_cancel_transitions_multiple_waiters() {
        let ctrl = Arc::new(JobControl::new());
        let waiters: Vec<_> = (0..6)
            .map(|_| {
                let c = ctrl.clone();
                tokio::spawn(async move {
                    while !c.wait_if_paused_or_cancelled().await {
                        tokio::task::yield_now().await;
                    }
                    true
                })
            })
            .collect();

        for _ in 0..200 {
            ctrl.pause();
            tokio::task::yield_now().await;
            ctrl.resume();
        }
        ctrl.pause();
        ctrl.cancel();

        for waiter in waiters {
            let res = tokio::time::timeout(Duration::from_secs(2), waiter)
                .await
                .expect("waiter deadlocked during rapid pause/resume/cancel transitions")
                .unwrap();
            assert!(res);
        }
        assert!(ctrl.is_cancelled());
    }

    #[tokio::test]
    async fn test_dedupe_keep_newest_valid_smart_by_type_and_write_pool_filter() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_newest_policy_test_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

        let mk_acc = |id: &str, ro: bool| GoogleAccount {
            id: id.into(),
            name: id.into(),
            email: format!("{}@test.local", id),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: "proj".into(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: ro,
            created_at: Utc::now(),
        };
        let acc_viewer = mk_acc("sa_viewer", false);
        let acc_contrib = mk_acc("sa_contrib", false);
        let acc_cm_locked = mk_acc("sa_cm_locked", true);
        let acc_cm_ok = mk_acc("sa_cm_ok", false);
        for a in [&acc_viewer, &acc_contrib, &acc_cm_locked, &acc_cm_ok] {
            db.upsert_account(a).await.unwrap();
        }
        let pool = AccountPool {
            id: "pool_mix".into(),
            name: "MixPool".into(),
            description: String::new(),
            account_ids: vec![
                "sa_viewer".into(),
                "sa_contrib".into(),
                "sa_cm_locked".into(),
                "sa_cm_ok".into(),
            ],
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 0,
            cooldown_base_secs: 15,
            created_at: Utc::now(),
        };
        db.upsert_pool(&pool).await.unwrap();

        let drive = DriveRecord {
            drive_id: "drv_smart".into(),
            account_id: "sa_viewer".into(),
            watch_account_id: String::new(),
            pool_id: "pool_mix".into(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "pilipili".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "10".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        db.upsert_drive(&drive).await.unwrap();

        let mk_role = |aid: &str, role: &str, can_up: bool, can_tm: bool| AccountDriveRole {
            account_id: aid.into(),
            drive_id: "drv_smart".into(),
            role: role.into(),
            can_read: true,
            can_upload: can_up,
            can_trash_move: can_tm,
            error: String::new(),
            checked_at: Utc::now(),
        };
        db.upsert_account_drive_role(&mk_role("sa_viewer", "viewer", false, false))
            .await
            .unwrap();
        db.upsert_account_drive_role(&mk_role("sa_contrib", "contributor", true, false))
            .await
            .unwrap();
        db.upsert_account_drive_role(&mk_role("sa_cm_locked", "content_manager", true, true))
            .await
            .unwrap();
        db.upsert_account_drive_role(&mk_role("sa_cm_ok", "content_manager", true, true))
            .await
            .unwrap();

        // 1. Write pool role filtering: trash/move allows ONLY unlocked content_manager; upload allows contributor + unlocked CM
        let (trash_accts, _, _, _) = coord
            .resolve_drive_write_pool(&drive, &acc_viewer, Some("pool_mix"), true)
            .await;
        assert_eq!(trash_accts.len(), 1);
        assert_eq!(trash_accts[0].id, "sa_cm_ok");

        let (upload_accts, _, _, _) = coord
            .resolve_drive_write_pool(&drive, &acc_viewer, Some("pool_mix"), false)
            .await;
        assert_eq!(upload_accts.len(), 2);
        assert!(upload_accts.iter().any(|a| a.id == "sa_contrib"));
        assert!(upload_accts.iter().any(|a| a.id == "sa_cm_ok"));

        // 2. Dedupe KeepNewestValid & SmartByType
        let mk_file = |id: &str, name: &str, size: i64, mt: i64| CloudNode {
            id: id.into(),
            drive_id: "drv_smart".into(),
            parent_id: "drv_smart".into(),
            name: name.into(),
            mime_type: "application/octet-stream".into(),
            is_dir: false,
            size,
            md5_checksum: format!("md5_{}", id),
            modified_time: mt,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        let nodes = vec![
            // NFO group: 0B newest (must trash!), 1KB newer (valid newest), 5KB older
            mk_file("nfo_zero", "tvshow.nfo", 0, 3000),
            mk_file("nfo_new_small", "tvshow.nfo", 1024, 2000),
            mk_file("nfo_old_big", "tvshow.nfo", 5120, 1000),
            // MKV group: 300MB newer vs 800MB older
            mk_file("vid_new_small", "E01.mkv", 300_000_000, 2000),
            mk_file("vid_old_big", "E01.mkv", 800_000_000, 1000),
        ];
        db.replace_drive_tree(&drive, &nodes).await.unwrap();

        // KeepNewestValid: trashes nfo_zero + nfo_old_big + vid_old_big (keeps nfo_new_small & vid_new_small)
        let rep_newest = coord
            .reconcile_drive_duplicates(
                "drv_smart",
                &DriveDedupeOptions {
                    dry_run: true,
                    size_mismatch_policy: SizeMismatchPolicy::KeepNewestValid,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(rep_newest.zero_byte_files_trashed, 1);
        assert_eq!(rep_newest.mismatch_files_trashed, 2);
        assert!(rep_newest
            .actions
            .iter()
            .any(|a| a.kind == "trash_older_file" && a.node_id == "nfo_old_big"));
        assert!(rep_newest
            .actions
            .iter()
            .any(|a| a.kind == "trash_older_file" && a.node_id == "vid_old_big"));

        // SmartByType: NFO keeps newer (trashes nfo_old_big), MKV keeps largest (trashes vid_new_small)!
        let rep_smart = coord
            .reconcile_drive_duplicates(
                "drv_smart",
                &DriveDedupeOptions {
                    dry_run: true,
                    size_mismatch_policy: SizeMismatchPolicy::SmartByType,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(rep_smart.zero_byte_files_trashed, 1);
        assert_eq!(rep_smart.mismatch_files_trashed, 2);
        assert!(rep_smart
            .actions
            .iter()
            .any(|a| a.kind == "trash_older_file" && a.node_id == "nfo_old_big"));
        assert!(rep_smart
            .actions
            .iter()
            .any(|a| a.kind == "trash_smaller_file" && a.node_id == "vid_new_small"));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_auto_meta_download_and_upload_concurrency_sizing() {
        // Drive API auto mode follows empirically calibrated Stream x Carrier sizing
        assert_eq!(SyncCoordinator::resolve_meta_download_concurrency(0, 1, false, 200), 16);
        assert_eq!(SyncCoordinator::resolve_meta_download_concurrency(0, 3, false, 200), 18);
        assert_eq!(SyncCoordinator::resolve_meta_download_concurrency(0, 5, false, 200), 30);
        assert_eq!(SyncCoordinator::resolve_meta_download_concurrency(0, 10, false, 200), 48);
        assert_eq!(SyncCoordinator::resolve_meta_download_concurrency(0, 20, false, 200), 80);
        assert_eq!(SyncCoordinator::resolve_meta_download_concurrency(0, 40, false, 200), 96);
        // Never exceeds pending item count
        assert_eq!(SyncCoordinator::resolve_meta_download_concurrency(0, 20, false, 3), 3);
        // Local mount auto mode stays gentle at 4 to avoid saturating Rclone VFS
        assert_eq!(SyncCoordinator::resolve_meta_download_concurrency(0, 20, true, 100), 4);
        // Explicit manual override honored up to recommended cap, and overridable via cap_override
        assert_eq!(SyncCoordinator::resolve_meta_download_concurrency(12, 20, false, 100), 12);
        assert_eq!(SyncCoordinator::resolve_meta_download_streams(40, 1, 1, 0, false, 200), 24);
        assert_eq!(SyncCoordinator::resolve_meta_download_streams(40, 1, 1, 48, false, 200), 40);
        assert_eq!(SyncCoordinator::resolve_meta_download_streams(200, 50, 2, 0, false, 300), 200);
        // Upload / cloud-write streams: single auto=4 (cap 6), 2..3 auto=6, 4+ auto=8 (cap 12), override cap 16
        assert_eq!(SyncCoordinator::resolve_meta_upload_concurrency(0, 1, 50), 4);
        assert_eq!(SyncCoordinator::resolve_meta_upload_concurrency(0, 2, 50), 6);
        assert_eq!(SyncCoordinator::resolve_meta_upload_concurrency(0, 20, 50), 8);
        assert_eq!(SyncCoordinator::resolve_meta_upload_concurrency(16, 20, 50), 12);
        assert_eq!(SyncCoordinator::resolve_meta_upload_streams(16, 20, 16, 50), 16);
        assert_eq!(SyncCoordinator::resolve_cloud_write_streams(0, 1, false), 4);
        assert_eq!(SyncCoordinator::resolve_cloud_write_streams(10, 1, false), 6);
        assert_eq!(SyncCoordinator::resolve_cloud_write_streams(10, 1, true), 8);
        assert_eq!(SyncCoordinator::resolve_cloud_write_streams(16, 10, false), 12);
        assert_eq!(SyncCoordinator::resolve_cloud_write_streams(16, 10, true), 16);
    }

    #[test]
    fn test_staged_overlay_atomic_commit_and_rename_sibling_protection() {
        let tmp_dir = std::env::temp_dir().join(format!("strmflow_ov_test_{}", Uuid::new_v4()));
        let _ = std::fs::create_dir_all(&tmp_dir);
        let db = Database::open(&tmp_dir.join("ov.db")).unwrap();

        let drive = DriveRecord {
            drive_id: "drv1".into(),
            account_id: "a1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "gdshare".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_old".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        let bdb = db.blocking();
        bdb.upsert_drive(&drive).unwrap();
        let initial_nodes = vec![
            CloudNode {
                id: "dir_anime".into(),
                drive_id: "drv1".into(),
                parent_id: "drv1".into(),
                name: "Anime".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "dup_a".into(),
                drive_id: "drv1".into(),
                parent_id: "dir_anime".into(),
                name: "E01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1000,
                md5_checksum: "md5a".into(),
                modified_time: 2,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "dup_b".into(),
                drive_id: "drv1".into(),
                parent_id: "dir_anime".into(),
                name: "E01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1000,
                md5_checksum: "md5b".into(),
                modified_time: 3,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "del_me".into(),
                drive_id: "drv1".into(),
                parent_id: "dir_anime".into(),
                name: "E02.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 900,
                md5_checksum: "md5c".into(),
                modified_time: 4,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ];
        bdb.replace_drive_tree(&drive, &initial_nodes).unwrap();

        // Stage rename of dup_a -> E01_alt.mkv and delete of del_me in overlay ONLY (DB untouched yet!)
        let mut overlay = StagedTreeOverlay::default();
        let mut renamed_a = initial_nodes[1].clone();
        renamed_a.name = "E01_alt.mkv".into();
        overlay.upsert(renamed_a);
        overlay.mark_deleted_file("del_me".into());

        // Before commit, SQLite still holds pre-batch state & old token (crash-safe!)
        assert_eq!(
            bdb.resolve_node_path("dup_a").unwrap().as_deref(),
            Some("/gdshare/Anime/E01.mkv")
        );
        assert!(bdb.get_node("del_me").unwrap().is_some());
        assert_eq!(bdb.get_drive("drv1").unwrap().unwrap().start_page_token, "tok_old");

        // Overlay sees post-mutation paths AND detects surviving sibling dup_b for dup_a's old name
        assert_eq!(
            overlay.resolve_node_path(&bdb, "dup_a").unwrap().as_deref(),
            Some("/gdshare/Anime/E01_alt.mkv")
        );
        assert!(overlay
            .find_surviving_sibling(&bdb, "drv1", "dir_anime", "E01.mkv", "dup_a")
            .unwrap());
        assert!(!overlay
            .find_surviving_sibling(&bdb, "drv1", "dir_anime", "E02.mkv", "del_me")
            .unwrap());

        // Atomic single-transaction commit advances tree AND token together
        let ordered = overlay.ordered_upserts();
        bdb.commit_incremental_batch(
            "drv1",
            &ordered,
            &overlay.deleted_dir_ids,
            &overlay.deleted_file_ids,
            Some("tok_new"),
        )
        .unwrap();
        assert_eq!(
            bdb.resolve_node_path("dup_a").unwrap().as_deref(),
            Some("/gdshare/Anime/E01_alt.mkv")
        );
        assert!(bdb.get_node("del_me").unwrap().is_none());
        assert_eq!(bdb.get_drive("drv1").unwrap().unwrap().start_page_token, "tok_new");

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_pure_attribute_touch_and_sync_rclone_barrier_rules() {
        let mk_node = |md5: &str, size: i64| CloudNode {
            id: "f1".into(),
            drive_id: "d1".into(),
            parent_id: "p1".into(),
            name: "Ep01.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size,
            md5_checksum: md5.into(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        // Same path + same md5 + same size => pure permission/attribute touch
        let n_same = mk_node("abc", 1024);
        assert!(is_pure_attribute_touch(
            false,
            Some("/d/Anime/Ep01.mkv"),
            Some("/d/Anime/Ep01.mkv"),
            "abc",
            1024,
            Some(&n_same)
        ));
        // Same path + changed md5 => wash upgrade, NOT pure attribute touch
        let n_wash = mk_node("xyz", 2048);
        assert!(!is_pure_attribute_touch(
            false,
            Some("/d/Anime/Ep01.mkv"),
            Some("/d/Anime/Ep01.mkv"),
            "abc",
            1024,
            Some(&n_wash)
        ));
        // Same path directory touch => skip recursive refresh
        assert!(is_pure_attribute_touch(
            true,
            Some("/d/Anime"),
            Some("/d/Anime"),
            "",
            0,
            None
        ));
        // Moved directory => NOT pure touch
        assert!(!is_pure_attribute_touch(
            true,
            Some("/d/Aniup/Show"),
            Some("/d/Anime/Show"),
            "",
            0,
            None
        ));

        // Outbound webhook + Rclone target should enable sync Rclone barrier even in DirectUrl mode
        let mut cfg = AppConfig::default();
        cfg.rclone_targets.push(RcloneTarget {
            id: "r1".into(),
            name: "r1".into(),
            enabled: true,
            host: "http://127.0.0.1:5572".into(),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 30,
            wait_sync: false,
            regex_mappings: vec![],
            mappings: vec![],
        });
        assert!(!should_use_sync_rclone_barrier(&[], &cfg));
        cfg.outbound_webhooks.push(OutboundWebhookConfig {
            id: "w1".into(),
            name: "symedia".into(),
            enabled: true,
            url: "http://127.0.0.1:8095/webhook".into(),
            format: WebhookFormat::Clouddrive2Compat,
            secret: String::new(),
            clear_secret: false,
            notify_unmatched: true,
            expand_folder_delete: false,
            headers: HashMap::new(),
            custom_body_template: String::new(),
            timeout_seconds: 60,
            path_mappings: vec![],
            regex_mappings: vec![],
        });
        assert!(should_use_sync_rclone_barrier(&[], &cfg));
    }

    #[test]
    fn test_sync_coordinator_join_rel_enforces_root_containment() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("strm_root");
        std::fs::create_dir_all(&base).unwrap();

        for bad in [
            r"..\canary.mkv",
            "../canary.mkv",
            "..",
            ".",
            "a/../../b.mkv",
            "/abs/escape.mkv",
            "foo\0bar.mkv",
        ] {
            assert!(
                SyncCoordinator::join_rel(&base, bad).is_err(),
                "SyncCoordinator::join_rel must reject '{}'",
                bad
            );
        }

        let ok = SyncCoordinator::join_rel(&base, "Anime/Season 1/poster.jpg").unwrap();
        assert_eq!(ok, base.join("Anime").join("Season 1").join("poster.jpg"));
        assert!(ok.starts_with(&base));
    }

    #[tokio::test]
    async fn test_apply_changes_to_task_lazy_delete_guard_skips_walk_when_zero_deletes() {
        let tmp_dir =
            std::env::temp_dir().join(format!("strmflow_lazy_del_guard_{}", Uuid::new_v4()));
        let strm_dir = tmp_dir.join("strm");
        std::fs::create_dir_all(strm_dir.join("ShowA")).unwrap();
        // Seed an existing STRM file
        std::fs::write(strm_dir.join("ShowA/Existing.strm"), b"/mnt/ShowA/Existing.mkv").unwrap();

        let db = Database::open(&tmp_dir.join("lazy.db")).unwrap();
        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        let acc = GoogleAccount {
            id: "acc_lazy".into(),
            name: "Acc".into(),
            email: "lazy@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            created_at: Utc::now(),
        };
        let drive = DriveRecord {
            drive_id: "drv_lazy".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "MediaDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 2,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        let mut task = SyncTask {
            id: "task_lazy".into(),
            name: "LazyTask".into(),
            enabled: true,
            drive_id: drive.drive_id.clone(),
            cloud_monitor_path: "/MediaDrive".into(),
            cloud_monitor_folder_id: String::new(),
            local_mount_root: "/mnt".into(),
            strm_output_dir: strm_dir.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 300,
            full_sync_interval_hours: 0,
            num_threads: 0,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Local,
            cloud_link_type: CloudLinkType::Alist,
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
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: String::new(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: true,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 50,
            max_delete_ratio: 0.3,
            last_run_at: None,
            last_status: String::new(),
        };
        let cfg = AppConfig::default();
        let overlay = StagedTreeOverlay::default();

        // 1) Addition-only batch (planned_strm_deletes == 0) must NOT call count_surviving_main_strms
        test_reset_count_surviving_calls_for_dir(&strm_dir);
        let add_change = ResolvedCloudChange {
            file_id: "f_new".into(),
            is_dir: false,
            old_path: None,
            new_path: Some("/MediaDrive/ShowA/NewEp.mkv".into()),
            old_name: String::new(),
            old_parent_id: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(CloudNode {
                id: "f_new".into(),
                drive_id: drive.drive_id.clone(),
                parent_id: "p_show".into(),
                name: "NewEp.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024 * 100,
                md5_checksum: "abc".into(),
                modified_time: 100,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            }),
            deleted_subtree_files: 0,
        };
        let (stats, _) = coord
            .apply_changes_to_task(&task, &acc, &drive, &[add_change], &overlay, &cfg, "inc", false)
            .await
            .unwrap();
        assert_eq!(stats.strm_created, 1);
        assert!(strm_dir.join("ShowA/NewEp.strm").exists());
        assert_eq!(test_count_surviving_calls_for_dir(&strm_dir), 0);

        // 2) Delete in dry_run mode must also skip count_surviving_main_strms
        let del_change = ResolvedCloudChange {
            file_id: "f_exist".into(),
            is_dir: false,
            old_path: Some("/MediaDrive/ShowA/Existing.mkv".into()),
            new_path: None,
            old_name: "Existing.mkv".into(),
            old_parent_id: String::new(),
            old_md5: String::new(),
            old_size: 100,
            new_node: None,
            deleted_subtree_files: 0,
        };
        let _ = coord
            .apply_changes_to_task(
                &task,
                &acc,
                &drive,
                std::slice::from_ref(&del_change),
                &overlay,
                &cfg,
                "inc",
                true,
            )
            .await
            .unwrap();
        assert_eq!(test_count_surviving_calls_for_dir(&strm_dir), 0);

        // 3) Real delete with circuit_breaker_enabled=true DOES run lazy count once
        let (del_stats, _) = coord
            .apply_changes_to_task(
                &task,
                &acc,
                &drive,
                std::slice::from_ref(&del_change),
                &overlay,
                &cfg,
                "inc",
                false,
            )
            .await
            .unwrap();
        assert_eq!(del_stats.strm_deleted, 1);
        assert_eq!(test_count_surviving_calls_for_dir(&strm_dir), 1);

        // 4) Real delete with circuit_breaker_enabled=false skips count_surviving_main_strms
        task.circuit_breaker_enabled = false;
        test_reset_count_surviving_calls_for_dir(&strm_dir);
        let del_new = ResolvedCloudChange {
            file_id: "f_new".into(),
            is_dir: false,
            old_path: Some("/MediaDrive/ShowA/NewEp.mkv".into()),
            new_path: None,
            old_name: "NewEp.mkv".into(),
            old_parent_id: String::new(),
            old_md5: String::new(),
            old_size: 100,
            new_node: None,
            deleted_subtree_files: 0,
        };
        let (del_stats2, _) = coord
            .apply_changes_to_task(&task, &acc, &drive, &[del_new], &overlay, &cfg, "inc", false)
            .await
            .unwrap();
        assert_eq!(del_stats2.strm_deleted, 1);
        assert_eq!(test_count_surviving_calls_for_dir(&strm_dir), 0);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_emit_log_buffered_writer_persists_and_rotates() {
        let tmp_dir =
            std::env::temp_dir().join(format!("strmflow_log_writer_{}", Uuid::new_v4()));
        let data_dir = tmp_dir.join("data");
        let log_dir = tmp_dir.join("logs");
        std::fs::create_dir_all(&data_dir).unwrap();
        let db = Database::open(&data_dir.join("log.db")).unwrap();
        let mut cfg = AppConfig::default();
        cfg.logging.log_save_enabled = true;
        cfg.logging.log_dir = log_dir.to_string_lossy().to_string();
        db.save_config(&cfg).await.unwrap();

        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        let mut rx = coord.log_tx.subscribe();
        coord.emit_log("INFO", "BufferedTest", "line-one");
        coord.emit_log("WARN", "BufferedTest", "line-two");

        // In-memory ring and broadcast are updated immediately
        let ring = coord.get_buffered_logs();
        assert_eq!(ring.len(), 2);
        assert_eq!(rx.recv().await.unwrap().message, "line-one");
        assert_eq!(rx.recv().await.unwrap().message, "line-two");

        // Background writer flushes lines to daily log file asynchronously
        let today_file = log_dir.join(format!("strmflow-{}.log", Utc::now().format("%Y-%m-%d")));
        let mut content = String::new();
        for _ in 0..40 {
            if let Ok(s) = std::fs::read_to_string(&today_file) {
                if s.contains("line-one") && s.contains("line-two") {
                    content = s;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(content.contains("line-one"), "expected line-one in {}", content);
        assert!(content.contains("line-two"), "expected line-two in {}", content);

        // Verify date rotation in write_log_entry_buffered
        let rot_dir = tmp_dir.join("rot_logs");
        let mut state = None;
        crate::logging::write_log_entry_buffered(
            &mut state,
            &LogWriteEntry {
                log_dir: rot_dir.clone(),
                date: "2026-01-01".into(),
                line: "day1-msg".into(),
                max_size_bytes: 0,
            },
        );
        crate::logging::write_log_entry_buffered(
            &mut state,
            &LogWriteEntry {
                log_dir: rot_dir.clone(),
                date: "2026-01-02".into(),
                line: "day2-msg".into(),
                max_size_bytes: 0,
            },
        );
        if let Some(mut w) = state.take() {
            w.flush().unwrap();
        }
        assert!(std::fs::read_to_string(rot_dir.join("strmflow-2026-01-01.log"))
            .unwrap()
            .contains("day1-msg"));
        assert!(std::fs::read_to_string(rot_dir.join("strmflow-2026-01-02.log"))
            .unwrap()
            .contains("day2-msg"));

        // Verify FlushAndClose drops the open file handle so deleting today's log file
        // allows subsequent logs to recreate and write to today's file cleanly.
        coord.flush_and_close_log_writer().await;
        std::fs::remove_file(&today_file).unwrap();
        assert!(!today_file.exists());

        coord.emit_log("INFO", "BufferedTest", "after-clear-line");
        let mut after_clear = String::new();
        for _ in 0..40 {
            if let Ok(s) = std::fs::read_to_string(&today_file) {
                if s.contains("after-clear-line") {
                    after_clear = s;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(
            after_clear.contains("after-clear-line"),
            "expected recreated log file to contain after-clear-line, got: {}",
            after_clear
        );

        // Verify explicit shutdown flushes pending logs and exits even while another clone exists
        let _detached_clone = coord.clone();
        coord.emit_log("INFO", "BufferedTest", "before-shutdown-line");
        coord.shutdown_log_writer().await;
        let final_content = std::fs::read_to_string(&today_file).unwrap();
        assert!(
            final_content.contains("before-shutdown-line"),
            "expected shutdown flush to persist before-shutdown-line, got: {}",
            final_content
        );
        assert!(coord.log_writer.is_stopped());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_emit_log_warns_once_per_config_revision_on_invalid_log_dir() {
        use tracing_subscriber::layer::SubscriberExt;

        #[derive(Clone, Default)]
        struct CaptureWriter(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for CaptureWriter {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for CaptureWriter {
            type Writer = CaptureWriter;
            fn make_writer(&'a self) -> Self::Writer {
                self.clone()
            }
        }

        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let allowed_dir = tmp.path().join("allowed");
        let outside_a = tmp.path().join("outside_a");
        let outside_b = tmp.path().join("outside_b");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&allowed_dir).unwrap();
        std::fs::create_dir_all(&outside_a).unwrap();
        std::fs::create_dir_all(&outside_b).unwrap();

        let db = Database::open(&data_dir.join("warn_once.db")).unwrap();
        let mut cfg = AppConfig::default();
        cfg.logging.log_save_enabled = true;
        cfg.logging.log_dir = outside_a.to_string_lossy().to_string();
        db.blocking().save_config(&cfg).unwrap();

        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_allowed_local_roots(vec![allowed_dir]);

        let buf = CaptureWriter::default();
        let subscriber = tracing_subscriber::registry()
            .with(tracing_subscriber::EnvFilter::new("info"))
            .with(
                tracing_subscriber::fmt::layer()
                    .json()
                    .with_writer(buf.clone()),
            );

        tracing::subscriber::with_default(subscriber, || {
            for i in 0..5 {
                coord.emit_log("INFO", "WarnOnceTest", format!("msg-a-{}", i));
            }
            let first_output = String::from_utf8(buf.0.lock().clone()).unwrap();
            let first_warn_count = first_output
                .matches("Skipping disk log write because logging.log_dir failed confinement validation")
                .count();
            assert_eq!(
                first_warn_count, 1,
                "expected confinement warning to be logged exactly once for the first config revision"
            );

            let mut next_logging = coord.logging_config();
            next_logging.log_dir = outside_b.to_string_lossy().to_string();
            coord.update_logging_config(next_logging);

            for i in 0..3 {
                coord.emit_log("INFO", "WarnOnceTest", format!("msg-b-{}", i));
            }
            let second_output = String::from_utf8(buf.0.lock().clone()).unwrap();
            let second_warn_count = second_output
                .matches("Skipping disk log write because logging.log_dir failed confinement validation")
                .count();
            assert_eq!(
                second_warn_count, 2,
                "expected confinement warning to be logged once again after config update"
            );
        });
    }

    #[test]
    fn test_emit_log_dispatches_matching_tracing_levels_and_structured_fields() {
        use tracing_subscriber::layer::SubscriberExt;

        #[derive(Clone, Default)]
        struct CaptureWriter(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for CaptureWriter {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for CaptureWriter {
            type Writer = CaptureWriter;
            fn make_writer(&'a self) -> Self::Writer {
                self.clone()
            }
        }

        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(&tmp.path().join("emit_levels.db")).unwrap();
        let mut cfg = AppConfig::default();
        cfg.logging.log_save_enabled = false;
        cfg.logging.log_level = "debug".to_string();
        db.blocking().save_config(&cfg).unwrap();

        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let buf = CaptureWriter::default();
        let subscriber = tracing_subscriber::registry()
            .with(tracing_subscriber::EnvFilter::new("debug"))
            .with(
                tracing_subscriber::fmt::layer()
                    .json()
                    .with_writer(buf.clone()),
            );

        tracing::subscriber::with_default(subscriber, || {
            coord.emit_log("ERROR", "SyncErr", "err-msg");
            coord.emit_log("WARN", "SyncWarn", "warn-msg");
            coord.emit_log("INFO", "SyncInfo", "info-msg");
            coord.emit_log("SUCCESS", "SyncOk", "success-msg");
            coord.emit_log("DEBUG", "SyncDbg", "debug-msg");
        });

        let output = String::from_utf8(buf.0.lock().clone()).unwrap();
        let records: Vec<serde_json::Value> = output
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("each log line must be valid JSON"))
            .collect();
        assert_eq!(records.len(), 5, "expected 5 tracing records, got: {}", output);

        let expected = [
            ("ERROR", "ERROR", "SyncErr", "err-msg"),
            ("WARN", "WARN", "SyncWarn", "warn-msg"),
            ("INFO", "INFO", "SyncInfo", "info-msg"),
            ("INFO", "SUCCESS", "SyncOk", "success-msg"),
            ("DEBUG", "DEBUG", "SyncDbg", "debug-msg"),
        ];
        for (rec, (tr_lvl, ev_lvl, scope, msg)) in records.iter().zip(expected.iter()) {
            assert_eq!(rec["level"].as_str(), Some(*tr_lvl));
            assert_eq!(rec["fields"]["event_level"].as_str(), Some(*ev_lvl));
            assert_eq!(rec["fields"]["scope"].as_str(), Some(*scope));
            assert!(rec["fields"]["event_id"].as_u64().is_some());
            assert_eq!(rec["fields"]["message"].as_str(), Some(*msg));
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn test_full_local_sync_offloads_to_blocking_pool() {
        let tmp_dir =
            std::env::temp_dir().join(format!("strmflow_full_local_bg_{}", Uuid::new_v4()));
        let mount_dir = tmp_dir.join("mount");
        let strm_dir = tmp_dir.join("strm");
        std::fs::create_dir_all(mount_dir.join("MovieA")).unwrap();
        std::fs::write(mount_dir.join("MovieA/Film.mkv"), vec![0u8; 32]).unwrap();
        std::fs::write(mount_dir.join("MovieA/Film.nfo"), b"<movie/>").unwrap();

        let db = Database::open(&tmp_dir.join("local.db")).unwrap();
        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        let task = SyncTask {
            id: "task_local".into(),
            name: "LocalTask".into(),
            enabled: true,
            drive_id: String::new(),
            cloud_monitor_path: String::new(),
            cloud_monitor_folder_id: String::new(),
            local_mount_root: mount_dir.to_string_lossy().to_string(),
            strm_output_dir: strm_dir.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 300,
            full_sync_interval_hours: 0,
            num_threads: 0,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Local,
            cloud_link_type: CloudLinkType::Alist,
            cloud_base_url: String::new(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: true,
            meta_download_source: MetaDownloadSource::LocalMount,
            meta_exts: ".nfo".into(),
            conflict_policy: MetaConflictPolicy::CloudOverwrite,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: String::new(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: true,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 50,
            max_delete_ratio: 0.3,
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_task(&task).await.unwrap();

        let stats = coord
            .run_task_full_sync(&task.id, SyncTriggerMode::FullLocal, false, false)
            .await
            .unwrap();
        assert_eq!(stats.strm_created, 1);
        assert_eq!(stats.meta_downloaded, 1);
        assert!(strm_dir.join("MovieA/Film.strm").exists());
        assert_eq!(
            std::fs::read_to_string(strm_dir.join("MovieA/Film.nfo")).unwrap(),
            "<movie/>"
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_task_sync_releases_drive_lock_before_slow_downstream_webhook() {
        use axum::{routing::post, Router};

        let tmp_dir = std::env::temp_dir().join(format!("sf_lock_webhook_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let mount_dir = tmp_dir.join("mount");
        let strm_dir = tmp_dir.join("strm");
        std::fs::create_dir_all(mount_dir.join("Movies")).unwrap();
        std::fs::create_dir_all(&strm_dir).unwrap();
        std::fs::write(mount_dir.join("Movies").join("Demo.mkv"), b"video").unwrap();

        let webhook_entered = Arc::new(tokio::sync::Notify::new());
        let webhook_release = Arc::new(tokio::sync::Notify::new());
        let entered_c = webhook_entered.clone();
        let release_c = webhook_release.clone();

        let app = Router::new().route(
            "/slow-hook",
            post(move || {
                let entered = entered_c.clone();
                let release = release_c.clone();
                async move {
                    entered.notify_one();
                    release.notified().await;
                    axum::http::StatusCode::OK
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.outbound_webhooks.push(OutboundWebhookConfig {
            id: "wh_slow".into(),
            name: "SlowHook".into(),
            enabled: true,
            url: format!("http://{}/slow-hook", addr),
            format: WebhookFormat::NativeJson,
            custom_body_template: String::new(),
            secret: String::new(),
            clear_secret: false,
            headers: HashMap::new(),
            timeout_seconds: 10,
            notify_unmatched: true,
            expand_folder_delete: false,
            regex_mappings: vec![],
            path_mappings: vec![],
        });
        db.save_config(&cfg).await.unwrap();

        let task = SyncTask {
            id: "task_slow_wh".into(),
            name: "SlowWebhookTask".into(),
            enabled: true,
            drive_id: "drv_conc".into(),
            cloud_monitor_path: "/Demo/Movies".into(),
            cloud_monitor_folder_id: String::new(),
            local_mount_root: mount_dir.to_string_lossy().to_string(),
            strm_output_dir: strm_dir.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: true,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 4,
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
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: ".nfo".into(),
            enable_paired_orphan_gc: false,
            protect_subtitles_on_delete: false,
            clean_empty_folders: false,
            direct_folder_delete_fastpath: false,
            circuit_breaker_enabled: false,
            max_delete_count: 200,
            max_delete_ratio: 0.5,
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_task(&task).await.unwrap();

        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let coord_bg = coord.clone();
        let sync_handle = tokio::spawn(async move {
            coord_bg
                .run_task_full_sync_with_policy(
                    "task_slow_wh",
                    SyncTriggerMode::FullLocal,
                    false,
                    false,
                    DuplicateStrmPolicy::Skip,
                )
                .await
        });

        // Wait until the sync has finished SQLite/STRM writes and entered the slow downstream webhook.
        tokio::time::timeout(Duration::from_secs(5), webhook_entered.notified())
            .await
            .expect("slow webhook should be invoked");

        // While the slow webhook is blocked, `drive_locks` for `drv_conc` MUST already be released
        // so an incoming real-time webhook or incremental sync can acquire it immediately.
        let drive_lock = coord.lock_for_drive("drv_conc");
        let acquired = drive_lock.try_lock();
        assert!(
            acquired.is_ok(),
            "drive_locks must NOT be held while downstream webhook is in progress"
        );
        drop(acquired);

        // Release the slow webhook and verify the sync completes cleanly.
        webhook_release.notify_one();
        let rep = tokio::time::timeout(Duration::from_secs(5), sync_handle)
            .await
            .expect("sync should finish once webhook responds")
            .unwrap()
            .unwrap();
        assert_eq!(rep.strm_created, 1);
        assert!(strm_dir.join("Movies").join("Demo.strm").exists());

        server_handle.abort();
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_maintenance_lock_does_not_block_drive_lock_during_phase1_or_dedupe() {
        let tmp_dir = std::env::temp_dir().join(format!("sf_maint_lock_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let maint_lock = coord.maintenance_lock_for_drive("drv_m1");
        let maint_guard = maint_lock.lock().await;

        // A second maintenance job on the same drive must be serialized.
        let maint_lock_2 = coord.maintenance_lock_for_drive("drv_m1");
        assert!(
            maint_lock_2.try_lock().is_err(),
            "concurrent maintenance job on the same drive must wait on maintenance_lock_for_drive"
        );

        // Meanwhile, an incoming webhook / incremental sync on the same drive MUST acquire drive_locks immediately.
        let drive_lock = coord.lock_for_drive("drv_m1");
        let drive_guard = drive_lock.try_lock();
        assert!(
            drive_guard.is_ok(),
            "drive_locks must remain free while a maintenance job holds maintenance_lock_for_drive"
        );
        drop(drive_guard);

        drop(maint_guard);
        assert!(maint_lock_2.try_lock().is_ok());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_job_control_cancelled_wakeup_and_already_cancelled() {
        // Already cancelled resolves immediately
        let ctrl_done = JobControl::new();
        ctrl_done.cancel();
        tokio::time::timeout(Duration::from_millis(100), ctrl_done.cancelled())
            .await
            .expect("already-cancelled JobControl::cancelled() should resolve immediately");

        // Ignores pause/resume notifications and wakes immediately on cancel()
        let ctrl = Arc::new(JobControl::new());
        let ctrl_waiter = ctrl.clone();
        let waiter = tokio::spawn(async move {
            ctrl_waiter.cancelled().await;
        });

        tokio::task::yield_now().await;
        ctrl.pause();
        ctrl.resume();
        tokio::time::sleep(Duration::from_millis(25)).await;
        assert!(
            !waiter.is_finished(),
            "pause/resume must not resolve JobControl::cancelled()"
        );

        let started = Instant::now();
        ctrl.cancel();
        tokio::time::timeout(Duration::from_millis(200), waiter)
            .await
            .expect("cancel() must wake JobControl::cancelled() promptly")
            .expect("waiter task should not panic");
        assert!(started.elapsed() < Duration::from_millis(200));
    }

    #[tokio::test]
    async fn test_stage_window_changes_is_read_only_and_cas_prevents_backwards_token_overwrite() {
        let tmp_dir = std::env::temp_dir().join(format!("sf_window_cas_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();

        let drive = DriveRecord {
            drive_id: "drv_win".into(),
            drive_name: "WinDrive".into(),
            account_id: "acc1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_100".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        let initial_nodes = vec![
            CloudNode {
                id: "dir_movies".into(),
                drive_id: "drv_win".into(),
                parent_id: "drv_win".into(),
                name: "Movies".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "file_old".into(),
                drive_id: "drv_win".into(),
                parent_id: "dir_movies".into(),
                name: "Old.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1000,
                md5_checksum: "md5old".into(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ];
        db.upsert_drive(&drive).await.unwrap();
        db.replace_drive_tree(&drive, &initial_nodes).await.unwrap();

        let deferred = vec![
            DriveChangeEntry {
                file_id: "file_new".into(),
                removed_or_trashed: false,
                node: Some(CloudNode {
                    id: "file_new".into(),
                    drive_id: "drv_win".into(),
                    parent_id: "dir_movies".into(),
                    name: "New.mkv".into(),
                    mime_type: "video/x-matroska".into(),
                    is_dir: false,
                    size: 2000,
                    md5_checksum: "md5new".into(),
                    modified_time: 2000,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                }),
            },
            DriveChangeEntry {
                file_id: "file_old".into(),
                removed_or_trashed: true,
                node: None,
            },
        ];

        // 1. Read-only staging must compute hints/paths WITHOUT mutating `gd_nodes` or `start_page_token`
        let (_overlay, hints, changed_paths, unresolved_del) =
            SyncCoordinator::stage_window_changes(&db.blocking(), deferred.clone()).unwrap();
        assert!(!unresolved_del);
        assert_eq!(hints.len(), 2);
        assert!(changed_paths.iter().any(|p| p.ends_with("/Movies/New.mkv")));
        assert!(changed_paths.iter().any(|p| p.ends_with("/Movies/Old.mkv")));
        assert!(db.get_node("file_new").await.unwrap().is_none());
        assert!(db.get_node("file_old").await.unwrap().is_some());
        assert_eq!(
            db.get_drive("drv_win").await.unwrap().unwrap().start_page_token,
            "tok_100"
        );

        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        // 2. If a concurrent incremental sync advanced cursor to `tok_200` during the unlocked gap,
        //    CAS commit must refuse to overwrite `start_page_token` backwards to `tok_150` or re-apply stale changes.
        db.refresh_drive_stats_and_token("drv_win", "tok_200")
            .await
            .unwrap();
        let applied_when_advanced = coord
            .commit_deferred_window_changes_cas_locked(
                "drv_win",
                "WinDrive",
                "tok_100",
                deferred.clone(),
                Some("tok_150"),
            )
            .await
            .unwrap();
        assert!(!applied_when_advanced);
        assert_eq!(
            db.get_drive("drv_win").await.unwrap().unwrap().start_page_token,
            "tok_200"
        );
        assert!(db.get_node("file_new").await.unwrap().is_none());

        // 3. When cursor still matches `token_before`, CAS commit atomically applies `gd_nodes` + `tok_150`.
        db.refresh_drive_stats_and_token("drv_win", "tok_100")
            .await
            .unwrap();
        let applied_when_matching = coord
            .commit_deferred_window_changes_cas_locked(
                "drv_win",
                "WinDrive",
                "tok_100",
                deferred,
                Some("tok_150"),
            )
            .await
            .unwrap();
        assert!(applied_when_matching);
        assert_eq!(
            db.get_drive("drv_win").await.unwrap().unwrap().start_page_token,
            "tok_150"
        );
        assert!(db.get_node("file_new").await.unwrap().is_some());
        assert!(db.get_node("file_old").await.unwrap().is_none());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_incremental_lock_serializes_concurrent_syncs_without_blocking_drive_lock() {
        let tmp_dir = std::env::temp_dir().join(format!("sf_inc_lock_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let inc_lock = coord.incremental_lock_for_drive("drv_inc1");
        let inc_guard = inc_lock.lock().await;

        // A second overlapping incremental sync on the same drive must wait on `drive_incremental_locks`
        // instead of duplicating the `[T0 -> T1]` fetch/Rclone barrier.
        let inc_lock_2 = coord.incremental_lock_for_drive("drv_inc1");
        assert!(
            inc_lock_2.try_lock().is_err(),
            "overlapping incremental syncs on the same drive must serialize on drive_incremental_locks"
        );

        // Meanwhile, `drive_locks` remains free during the unlocked Rclone barrier wait.
        let drive_lock = coord.lock_for_drive("drv_inc1");
        let drive_guard = drive_lock.try_lock();
        assert!(
            drive_guard.is_ok(),
            "drive_locks must remain free while drive_incremental_locks is held across Rclone waits"
        );
        drop(drive_guard);

        drop(inc_guard);
        assert!(inc_lock_2.try_lock().is_ok());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_tree_rebuild_reconciles_healthy_tasks_even_when_cursor_already_advanced() {
        let tmp_dir = std::env::temp_dir().join(format!("sf_tree_rec_adv_{}", Uuid::new_v4()));
        let mount_dir = tmp_dir.join("mount");
        let strm_dir = tmp_dir.join("strm");
        std::fs::create_dir_all(&mount_dir).unwrap();
        std::fs::create_dir_all(&strm_dir).unwrap();
        // Pre-existing stale STRM on disk that must be cleaned up by TreeRebuildReconcile.
        let old_strm = strm_dir.join("Old.strm");
        std::fs::write(&old_strm, "/mount/Movies/Old.mkv").unwrap();

        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let cfg = AppConfig::default();
        db.save_config(&cfg).await.unwrap();
        db.upsert_account(&GoogleAccount {
            id: "acc1".into(),
            name: "TestAcc".into(),
            email: "test@local".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        })
        .await
        .unwrap();

        // Phase 2 replaced `gd_nodes` with the mid-flight listing (New.mkv present, Old.mkv gone),
        // and a concurrent incremental sync already advanced `start_page_token` from `tok_100` to `tok_200`.
        let drive = DriveRecord {
            drive_id: "drv_rec_adv".into(),
            drive_name: "RecAdvDrive".into(),
            account_id: "acc1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            remark: String::new(),
            is_team_drive: false,
            start_page_token: "tok_200".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            total_nodes: 2,
        };
        let nodes = vec![
            CloudNode {
                id: "drv_rec_adv".into(),
                drive_id: "drv_rec_adv".into(),
                parent_id: String::new(),
                name: "RecAdvDrive".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "dir_movies".into(),
                drive_id: "drv_rec_adv".into(),
                parent_id: "drv_rec_adv".into(),
                name: "Movies".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "file_new".into(),
                drive_id: "drv_rec_adv".into(),
                parent_id: "dir_movies".into(),
                name: "New.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 2048,
                md5_checksum: "md5new".into(),
                modified_time: 2000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ];
        db.upsert_drive(&drive).await.unwrap();
        db.replace_drive_tree(&drive, &nodes).await.unwrap();

        let task = SyncTask {
            id: "task_rec_adv".into(),
            name: "RecAdvTask".into(),
            enabled: true,
            drive_id: "drv_rec_adv".into(),
            cloud_monitor_path: "/RecAdvDrive/Movies".into(),
            cloud_monitor_folder_id: "dir_movies".into(),
            local_mount_root: mount_dir.to_string_lossy().to_string(),
            strm_output_dir: strm_dir.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: true,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 4,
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
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: ".nfo".into(),
            enable_paired_orphan_gc: false,
            protect_subtitles_on_delete: false,
            clean_empty_folders: false,
            direct_folder_delete_fastpath: false,
            circuit_breaker_enabled: false,
            max_delete_count: 200,
            max_delete_ratio: 0.5,
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_task(&task).await.unwrap();

        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let lock = coord.lock_for_drive("drv_rec_adv");
        let _guard = lock.lock().await;
        let (all_ok, _) = coord
            .reconcile_tree_rebuild_window_locked(
                "drv_rec_adv",
                "RecAdvDrive",
                "tok_100",
                vec![DriveChangeEntry {
                    file_id: "file_stale".into(),
                    removed_or_trashed: false,
                    node: Some(CloudNode {
                        id: "file_stale".into(),
                        drive_id: "drv_rec_adv".into(),
                        parent_id: "dir_movies".into(),
                        name: "Stale.mkv".into(),
                        mime_type: "video/x-matroska".into(),
                        is_dir: false,
                        size: 1024,
                        md5_checksum: "md5stale".into(),
                        modified_time: 1500,
                        shortcut_target_id: String::new(),
                        shortcut_target_mime: String::new(),
                        trashed: false,
                    }),
                }],
                Some("tok_150"),
                vec![task],
                &cfg,
                true,
            )
            .await
            .unwrap();
        assert!(all_ok);

        // Cursor must NOT be overwritten backwards from `tok_200` to `tok_150`, and stale deferred
        // window changes must NOT be re-applied.
        assert_eq!(
            db.get_drive("drv_rec_adv").await.unwrap().unwrap().start_page_token,
            "tok_200"
        );
        assert!(db.get_node("file_stale").await.unwrap().is_none());

        // Crucially, `healthy_tasks` MUST still have been reconciled against `gd_nodes`:
        // `New.strm` created and orphaned `Old.strm` removed.
        assert!(
            strm_dir.join("New.strm").exists(),
            "New.strm must be created even when CAS returned applied=false"
        );
        assert!(
            !old_strm.exists(),
            "orphaned Old.strm must be deleted even when CAS returned applied=false"
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_tree_rebuild_does_not_advance_token_when_task_reconcile_fails() {
        let tmp_dir = std::env::temp_dir().join(format!("sf_tree_rec_fail_{}", Uuid::new_v4()));
        let mount_dir = tmp_dir.join("mount");
        let valid_strm_dir = tmp_dir.join("strm_ok");
        // A regular file path used as `strm_output_dir` causes `run_task_full_sync_body_locked`
        // to fail when creating the output directory.
        let blocking_file = tmp_dir.join("not_a_dir");
        std::fs::create_dir_all(&mount_dir).unwrap();
        std::fs::create_dir_all(&valid_strm_dir).unwrap();
        std::fs::write(&blocking_file, "blocker").unwrap();

        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let cfg = AppConfig::default();
        db.save_config(&cfg).await.unwrap();
        db.upsert_account(&GoogleAccount {
            id: "acc1".into(),
            name: "TestAcc".into(),
            email: "test@local".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        })
        .await
        .unwrap();

        let drive = DriveRecord {
            drive_id: "drv_rec_fail".into(),
            drive_name: "RecFailDrive".into(),
            account_id: "acc1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            remark: String::new(),
            is_team_drive: false,
            start_page_token: "tok_100".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            total_nodes: 2,
        };
        let initial_nodes = vec![
            CloudNode {
                id: "drv_rec_fail".into(),
                drive_id: "drv_rec_fail".into(),
                parent_id: String::new(),
                name: "RecFailDrive".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "dir_movies".into(),
                drive_id: "drv_rec_fail".into(),
                parent_id: "drv_rec_fail".into(),
                name: "Movies".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "file_old".into(),
                drive_id: "drv_rec_fail".into(),
                parent_id: "dir_movies".into(),
                name: "Old.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024,
                md5_checksum: "md5old".into(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ];
        db.upsert_drive(&drive).await.unwrap();
        db.replace_drive_tree(&drive, &initial_nodes).await.unwrap();

        let mk_task = |id: &str, out_dir: &std::path::Path| SyncTask {
            id: id.into(),
            name: id.into(),
            enabled: true,
            drive_id: "drv_rec_fail".into(),
            cloud_monitor_path: "/RecFailDrive/Movies".into(),
            cloud_monitor_folder_id: "dir_movies".into(),
            local_mount_root: mount_dir.to_string_lossy().to_string(),
            strm_output_dir: out_dir.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: true,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 4,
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
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: ".nfo".into(),
            enable_paired_orphan_gc: false,
            protect_subtitles_on_delete: false,
            clean_empty_folders: false,
            direct_folder_delete_fastpath: false,
            circuit_breaker_enabled: false,
            max_delete_count: 200,
            max_delete_ratio: 0.5,
            last_run_at: None,
            last_status: String::new(),
        };

        let failing_task = mk_task("task_fail", &blocking_file);
        let ok_task = mk_task("task_ok", &valid_strm_dir);
        db.upsert_task(&failing_task).await.unwrap();
        db.upsert_task(&ok_task).await.unwrap();

        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let deferred = vec![
            DriveChangeEntry {
                file_id: "file_new".into(),
                removed_or_trashed: false,
                node: Some(CloudNode {
                    id: "file_new".into(),
                    drive_id: "drv_rec_fail".into(),
                    parent_id: "dir_movies".into(),
                    name: "New.mkv".into(),
                    mime_type: "video/x-matroska".into(),
                    is_dir: false,
                    size: 2048,
                    md5_checksum: "md5new".into(),
                    modified_time: 2000,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                }),
            },
            DriveChangeEntry {
                file_id: "file_old".into(),
                removed_or_trashed: true,
                node: None,
            },
        ];

        // 1. When a healthy task fails inside `run_task_full_sync_body_locked`, deferred window
        //    changes are applied to `gd_nodes` with `token_to_commit = None`, and `start_page_token`
        //    must NOT advance to `tok_150`.
        let lock = coord.lock_for_drive("drv_rec_fail");
        let _guard = lock.lock().await;
        let (all_ok_fail, _) = coord
            .reconcile_tree_rebuild_window_locked(
                "drv_rec_fail",
                "RecFailDrive",
                "tok_100",
                deferred,
                Some("tok_150"),
                vec![failing_task],
                &cfg,
                true,
            )
            .await
            .unwrap();
        assert!(!all_ok_fail);
        assert!(db.get_node("file_new").await.unwrap().is_some());
        assert!(db.get_node("file_old").await.unwrap().is_none());
        assert_eq!(
            db.get_drive("drv_rec_fail")
                .await
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok_100",
            "start_page_token must NOT advance when any healthy task fails reconciliation"
        );

        // 2. When all healthy tasks succeed, `start_page_token` advances to `tok_150`.
        let (all_ok_pass, _) = coord
            .reconcile_tree_rebuild_window_locked(
                "drv_rec_fail",
                "RecFailDrive",
                "tok_100",
                Vec::new(),
                Some("tok_150"),
                vec![ok_task],
                &cfg,
                true,
            )
            .await
            .unwrap();
        assert!(all_ok_pass);
        assert!(valid_strm_dir.join("New.strm").exists());
        assert_eq!(
            db.get_drive("drv_rec_fail")
                .await
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok_150",
            "start_page_token must advance to pending_window_token once all healthy tasks succeed"
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    fn make_test_sa_account(id: &str, project_id: &str, enabled: bool) -> GoogleAccount {
        GoogleAccount {
            id: id.to_string(),
            name: format!("SA {}", id),
            email: format!("{}@example.iam.gserviceaccount.com", id),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: project_id.to_string(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(1000.0),
            enabled,
            read_only_lock: true,
            created_at: Utc::now(),
        }
    }

    fn make_test_meta_task(drive_id: &str, strm_dir: &Path, mount_dir: &Path) -> SyncTask {
        SyncTask {
            id: format!("task_{}", Uuid::new_v4().simple()),
            name: "MetaIncTask".into(),
            enabled: true,
            drive_id: drive_id.to_string(),
            cloud_monitor_path: "/MediaDrive".into(),
            cloud_monitor_folder_id: String::new(),
            local_mount_root: mount_dir.to_string_lossy().to_string(),
            strm_output_dir: strm_dir.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: true,
            poll_interval_seconds: 300,
            full_sync_interval_hours: 0,
            num_threads: 0,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Local,
            cloud_link_type: CloudLinkType::Alist,
            cloud_base_url: String::new(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: true,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo,.jpg,.srt".into(),
            conflict_policy: MetaConflictPolicy::CloudOverwrite,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: String::new(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: true,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: false,
            max_delete_count: 50,
            max_delete_ratio: 0.3,
            last_run_at: None,
            last_status: String::new(),
        }
    }

    #[tokio::test]
    async fn test_resolve_drive_read_pool_uses_o1_sqlite_queries_and_preserves_order() {
        let tmp_dir =
            std::env::temp_dir().join(format!("strmflow_o1_pool_{}", Uuid::new_v4()));
        let db = Database::open(&tmp_dir.join("pool.db")).unwrap();
        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 100.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let mut pool_ids = Vec::new();
        for i in 0..20 {
            let acc = make_test_sa_account(
                &format!("sa_{:02}", i),
                &format!("proj_{}", i % 4),
                i != 3 && i != 11,
            );
            db.upsert_account(&acc).await.unwrap();
            pool_ids.push(acc.id);
        }
        // Include a duplicate entry to verify deduplication preserves first-seen order.
        pool_ids.push("sa_00".to_string());

        let pool = AccountPool {
            id: "pool_20".into(),
            name: "Pool 20".into(),
            description: String::new(),
            account_ids: pool_ids,
            strategy: PoolScheduleStrategy::RoundRobin,
            max_concurrency: 12,
            cooldown_base_secs: 15,
            created_at: Utc::now(),
        };
        db.upsert_pool(&pool).await.unwrap();

        let primary = make_test_sa_account("sa_primary", "proj_0", true);
        let drive = DriveRecord {
            drive_id: "drv_pool_20".into(),
            account_id: primary.id.clone(),
            watch_account_id: String::new(),
            pool_id: pool.id.clone(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "MediaDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };

        db.reset_query_stats();
        let (resolved, pkey, strat, conc, cd) =
            coord.resolve_drive_read_pool(&drive, &primary).await;
        assert_eq!(pkey, "pool_20");
        assert_eq!(strat, PoolScheduleStrategy::RoundRobin);
        assert_eq!(conc, 12);
        assert_eq!(cd, 15);
        assert_eq!(resolved.len(), 18, "2 disabled accounts must be excluded");
        let resolved_ids: Vec<&str> = resolved.iter().map(|a| a.id.as_str()).collect();
        let expected_ids: Vec<String> = (0..20)
            .filter(|&i| i != 3 && i != 11)
            .map(|i| format!("sa_{:02}", i))
            .collect();
        let expected_refs: Vec<&str> = expected_ids.iter().map(|s| s.as_str()).collect();
        assert_eq!(resolved_ids, expected_refs);

        let qstats = db.query_stats();
        assert_eq!(qstats.get_pool_calls, 1);
        assert_eq!(
            qstats.get_accounts_by_ids_calls, 1,
            "resolve_drive_read_pool must load all pool accounts in O(1) SQLite queries"
        );
        assert_eq!(
            qstats.get_account_calls, 0,
            "resolve_drive_read_pool must not loop per-account db.get_account()"
        );
        assert_eq!(qstats.get_drive_calls, 0);
        assert_eq!(qstats.list_drives_calls, 0);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_apply_changes_to_task_concurrent_meta_downloads_o1_pool_and_ordering() {
        use axum::{
            extract::{Path as AxumPath, State as AxumState},
            http::{HeaderMap, StatusCode},
            routing::get,
            Router,
        };

        #[derive(Clone)]
        struct MockDriveState {
            in_flight: Arc<AtomicUsize>,
            max_in_flight: Arc<AtomicUsize>,
            tokens_seen: Arc<Mutex<HashSet<String>>>,
            delay_ms: u64,
        }

        async fn handle_download(
            AxumState(st): AxumState<MockDriveState>,
            AxumPath(file_id): AxumPath<String>,
            headers: HeaderMap,
        ) -> (StatusCode, String) {
            let cur = st.in_flight.fetch_add(1, Ordering::AcqRel) + 1;
            st.max_in_flight.fetch_max(cur, Ordering::AcqRel);
            if let Some(auth) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
                st.tokens_seen.lock().insert(auth.to_string());
            }
            tokio::time::sleep(Duration::from_millis(st.delay_ms)).await;
            st.in_flight.fetch_sub(1, Ordering::AcqRel);
            (StatusCode::OK, format!("<nfo>{}</nfo>", file_id))
        }

        let mock_state = MockDriveState {
            in_flight: Arc::new(AtomicUsize::new(0)),
            max_in_flight: Arc::new(AtomicUsize::new(0)),
            tokens_seen: Arc::new(Mutex::new(HashSet::new())),
            delay_ms: 60,
        };
        let app = Router::new()
            .route("/files/:file_id", get(handle_download))
            .with_state(mock_state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let tmp_dir =
            std::env::temp_dir().join(format!("strmflow_inc_meta_conc_{}", Uuid::new_v4()));
        let strm_dir = tmp_dir.join("strm");
        let strm_dir_2 = tmp_dir.join("strm2");
        let mount_dir = tmp_dir.join("mnt");
        std::fs::create_dir_all(&strm_dir).unwrap();
        std::fs::create_dir_all(&strm_dir_2).unwrap();

        let db = Database::open(&tmp_dir.join("inc_meta.db")).unwrap();
        let hub = GoogleDriveHub::new("", 1000.0).unwrap();
        hub.set_test_drive_api_base(format!("http://{}", addr));

        let mut pool_account_ids = Vec::new();
        for i in 0..4 {
            let acc = make_test_sa_account(
                &format!("sa_dl_{}", i),
                &format!("proj_{}", i),
                true,
            );
            hub.seed_test_access_token(&acc.id, &format!("tok_{}", acc.id));
            db.upsert_account(&acc).await.unwrap();
            pool_account_ids.push(acc.id);
        }
        let primary_acc = db.get_account("sa_dl_0").await.unwrap().unwrap();
        let pool = AccountPool {
            id: "pool_dl_4".into(),
            name: "Download Pool 4".into(),
            description: String::new(),
            account_ids: pool_account_ids,
            strategy: PoolScheduleStrategy::RoundRobin,
            max_concurrency: 8,
            cooldown_base_secs: 15,
            created_at: Utc::now(),
        };
        db.upsert_pool(&pool).await.unwrap();

        let drive = DriveRecord {
            drive_id: "drv_inc_meta".into(),
            account_id: primary_acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: pool.id.clone(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "MediaDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "10".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 20,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        db.upsert_drive(&drive).await.unwrap();

        let coord = SyncCoordinator::new(
            db.clone(),
            hub,
            IntegrationDispatcher::new().unwrap(),
        );
        let task = make_test_meta_task(&drive.drive_id, &strm_dir, &mount_dir);
        let cfg = AppConfig::default();
        let overlay = StagedTreeOverlay::default();

        // Build M = 12 metadata files interleaved with 2 STRM videos + 1 new folder.
        let mut changes: Vec<ResolvedCloudChange> = Vec::new();
        changes.push(ResolvedCloudChange {
            file_id: "dir_show".into(),
            is_dir: true,
            old_path: None,
            new_path: Some("/MediaDrive/ShowA".into()),
            old_name: String::new(),
            old_parent_id: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: None,
            deleted_subtree_files: 0,
        });
        let mut expected_event_order: Vec<(&str, String)> = Vec::new();
        for i in 0..12 {
            if i == 0 || i == 6 {
                let ep_name = format!("Ep{:02}.mkv", i);
                let cp = format!("/MediaDrive/ShowA/{}", ep_name);
                expected_event_order.push(("strm", cp.clone()));
                changes.push(ResolvedCloudChange {
                    file_id: format!("vid_{:02}", i),
                    is_dir: false,
                    old_path: None,
                    new_path: Some(cp),
                    old_name: String::new(),
                    old_parent_id: String::new(),
                    old_md5: String::new(),
                    old_size: 0,
                    new_node: Some(CloudNode {
                        id: format!("vid_{:02}", i),
                        drive_id: drive.drive_id.clone(),
                        parent_id: "dir_show".into(),
                        name: ep_name,
                        mime_type: "video/x-matroska".into(),
                        is_dir: false,
                        size: 1024 * 1024 * 50,
                        md5_checksum: format!("md5_v_{}", i),
                        modified_time: 100,
                        trashed: false,
                        shortcut_target_id: String::new(),
                        shortcut_target_mime: String::new(),
                    }),
                    deleted_subtree_files: 0,
                });
            }
            let nfo_name = format!("Ep{:02}.nfo", i);
            let cp = format!("/MediaDrive/ShowA/{}", nfo_name);
            let fid = format!("meta_{:02}", i);
            expected_event_order.push(("metadata", cp.clone()));
            changes.push(ResolvedCloudChange {
                file_id: fid.clone(),
                is_dir: false,
                old_path: None,
                new_path: Some(cp),
                old_name: String::new(),
                old_parent_id: String::new(),
                old_md5: String::new(),
                old_size: 0,
                new_node: Some(CloudNode {
                    id: fid,
                    drive_id: drive.drive_id.clone(),
                    parent_id: "dir_show".into(),
                    name: nfo_name,
                    mime_type: "application/xml".into(),
                    is_dir: false,
                    size: 64,
                    md5_checksum: format!("md5_m_{}", i),
                    modified_time: 100,
                    trashed: false,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                }),
                deleted_subtree_files: 0,
            });
        }
        expected_event_order.push(("folder", "/MediaDrive/ShowA".to_string()));

        db.reset_query_stats();
        let t0 = Instant::now();
        let (stats, pd) = coord
            .apply_changes_to_task(&task, &primary_acc, &drive, &changes, &overlay, &cfg, "inc", false)
            .await
            .unwrap();
        let elapsed_ms = t0.elapsed().as_millis();

        assert_eq!(stats.strm_created, 2);
        assert_eq!(stats.meta_downloaded, 12);
        assert!(stats.errors.is_empty(), "Unexpected errors: {:?}", stats.errors);

        for i in 0..12 {
            let p = strm_dir.join(format!("ShowA/Ep{:02}.nfo", i));
            assert_eq!(
                std::fs::read_to_string(&p).unwrap(),
                format!("<nfo>meta_{:02}</nfo>", i)
            );
        }

        // Verify O(1) SQLite queries (zero per-file get_drive or get_account loops).
        let qstats = db.query_stats();
        assert_eq!(
            qstats.get_drive_calls, 0,
            "Incremental metadata downloads must reuse already-loaded DriveRecord"
        );
        assert_eq!(qstats.list_drives_calls, 0);
        assert_eq!(
            qstats.get_pool_calls, 1,
            "Read pool must be resolved at most once per sync batch"
        );
        assert_eq!(qstats.get_accounts_by_ids_calls, 1);
        assert_eq!(qstats.get_account_calls, 0);

        // Regression guard: must execute concurrently across multiple pool accounts and beat serial baseline.
        let peak = mock_state.max_in_flight.load(Ordering::Acquire);
        assert!(
            peak >= 4,
            "Expected concurrent metadata downloads (peak >= 4), observed peak_in_flight = {}",
            peak
        );
        let distinct_tokens = mock_state.tokens_seen.lock().len();
        assert!(
            distinct_tokens >= 2,
            "Expected downloads distributed across multiple pool accounts, saw {}",
            distinct_tokens
        );
        let serial_baseline_ms = 12 * mock_state.delay_ms as u128;
        assert!(
            elapsed_ms < serial_baseline_ms,
            "Concurrent download ({} ms) must be faster than serial baseline ({} ms)",
            elapsed_ms,
            serial_baseline_ms
        );

        // Verify exact DownstreamChangeEvent ordering (interleaved STRM + metadata, then folder).
        let pd = pd.expect("pending downstream must be present");
        let actual_order: Vec<(&str, String)> = pd
            .downstream_events
            .iter()
            .map(|e| (e.media_kind.as_str(), e.cloud_rel_path.clone()))
            .collect();
        assert_eq!(actual_order, expected_event_order);

        // Verify a shared cached_read_pool across multiple tasks resolves SQLite pool ONLY ONCE.
        let task2 = make_test_meta_task(&drive.drive_id, &strm_dir_2, &mount_dir);
        let mut shared_pool: Option<ResolvedReadPool> = None;
        let overlay_arc = Arc::new(overlay.clone());
        db.reset_query_stats();
        let (s1, _, _, _) = coord
            .apply_changes_to_task_with_pool(
                &task,
                &primary_acc,
                &drive,
                &changes,
                &overlay_arc,
                &cfg,
                "inc",
                false,
                &mut shared_pool,
            )
            .await
            .unwrap();
        let (s2, _, _, _) = coord
            .apply_changes_to_task_with_pool(
                &task2,
                &primary_acc,
                &drive,
                &changes,
                &overlay_arc,
                &cfg,
                "inc",
                false,
                &mut shared_pool,
            )
            .await
            .unwrap();
        assert_eq!(s1.meta_downloaded, 12);
        assert_eq!(s2.meta_downloaded, 12);
        let batch_qstats = db.query_stats();
        assert_eq!(batch_qstats.get_pool_calls, 1);
        assert_eq!(batch_qstats.get_accounts_by_ids_calls, 1);
        assert_eq!(batch_qstats.get_drive_calls, 0);
        assert_eq!(batch_qstats.get_account_calls, 0);

        server_handle.abort();
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_apply_changes_to_task_dry_run_and_local_mount_metadata() {
        let tmp_dir =
            std::env::temp_dir().join(format!("strmflow_inc_meta_modes_{}", Uuid::new_v4()));
        let strm_dir = tmp_dir.join("strm");
        let mount_dir = tmp_dir.join("mnt");
        std::fs::create_dir_all(mount_dir.join("ShowB")).unwrap();
        std::fs::write(mount_dir.join("ShowB/poster.jpg"), b"JPEGDATA").unwrap();
        std::fs::write(mount_dir.join("ShowB/movie.nfo"), b"<movie/>").unwrap();

        let db = Database::open(&tmp_dir.join("modes.db")).unwrap();
        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 100.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        let acc = make_test_sa_account("sa_mode", "proj_m", true);
        let drive = DriveRecord {
            drive_id: "drv_mode".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: "missing_pool".into(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "MediaDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 2,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        let mut task = make_test_meta_task(&drive.drive_id, &strm_dir, &mount_dir);
        let cfg = AppConfig::default();
        let overlay = StagedTreeOverlay::default();

        let changes = vec![
            ResolvedCloudChange {
                file_id: "m1".into(),
                is_dir: false,
                old_path: None,
                new_path: Some("/MediaDrive/ShowB/poster.jpg".into()),
                old_name: String::new(),
                old_parent_id: String::new(),
                old_md5: String::new(),
                old_size: 0,
                new_node: Some(CloudNode {
                    id: "m1".into(),
                    drive_id: drive.drive_id.clone(),
                    parent_id: "p_b".into(),
                    name: "poster.jpg".into(),
                    mime_type: "image/jpeg".into(),
                    is_dir: false,
                    size: 8,
                    md5_checksum: String::new(),
                    modified_time: 100,
                    trashed: false,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                }),
                deleted_subtree_files: 0,
            },
            ResolvedCloudChange {
                file_id: "m2".into(),
                is_dir: false,
                old_path: None,
                new_path: Some("/MediaDrive/ShowB/movie.nfo".into()),
                old_name: String::new(),
                old_parent_id: String::new(),
                old_md5: String::new(),
                old_size: 0,
                new_node: Some(CloudNode {
                    id: "m2".into(),
                    drive_id: drive.drive_id.clone(),
                    parent_id: "p_b".into(),
                    name: "movie.nfo".into(),
                    mime_type: "application/xml".into(),
                    is_dir: false,
                    size: 8,
                    md5_checksum: String::new(),
                    modified_time: 100,
                    trashed: false,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                }),
                deleted_subtree_files: 0,
            },
        ];

        // 1. Dry-run mode increments meta_downloaded without writing to disk or querying pool.
        db.reset_query_stats();
        let (dry_stats, dry_pd) = coord
            .apply_changes_to_task(&task, &acc, &drive, &changes, &overlay, &cfg, "inc", true)
            .await
            .unwrap();
        assert_eq!(dry_stats.meta_downloaded, 2);
        assert!(dry_pd.is_none());
        assert!(!strm_dir.join("ShowB/poster.jpg").exists());
        assert_eq!(db.query_stats().get_pool_calls, 0);

        // 2. LocalMount mode copies metadata locally through the shared concurrent runner.
        task.meta_download_source = MetaDownloadSource::LocalMount;
        let (lm_stats, _) = coord
            .apply_changes_to_task(&task, &acc, &drive, &changes, &overlay, &cfg, "inc", false)
            .await
            .unwrap();
        assert_eq!(lm_stats.meta_downloaded, 2);
        assert!(lm_stats.errors.is_empty(), "{:?}", lm_stats.errors);
        assert_eq!(std::fs::read(strm_dir.join("ShowB/poster.jpg")).unwrap(), b"JPEGDATA");
        assert_eq!(std::fs::read(strm_dir.join("ShowB/movie.nfo")).unwrap(), b"<movie/>");

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_concurrent_meta_downloads_429_backoff_and_pool_rotation() {
        use axum::{
            extract::{Path as AxumPath, State as AxumState},
            http::{HeaderMap, StatusCode},
            routing::get,
            Router,
        };

        #[derive(Clone)]
        struct RateLimitState {
            fail_all_429: Arc<AtomicBool>,
        }

        async fn handle_rl(
            AxumState(st): AxumState<RateLimitState>,
            AxumPath(file_id): AxumPath<String>,
            headers: HeaderMap,
        ) -> (StatusCode, String) {
            if st.fail_all_429.load(Ordering::Acquire) {
                return (
                    StatusCode::TOO_MANY_REQUESTS,
                    "429 rateLimitExceeded".to_string(),
                );
            }
            let auth = headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if auth.contains("tok_rl_0") {
                return (
                    StatusCode::TOO_MANY_REQUESTS,
                    "429 userRateLimitExceeded".to_string(),
                );
            }
            (StatusCode::OK, format!("ok:{}", file_id))
        }

        let rl_state = RateLimitState {
            fail_all_429: Arc::new(AtomicBool::new(false)),
        };
        let app = Router::new()
            .route("/files/:file_id", get(handle_rl))
            .with_state(rl_state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let tmp_dir =
            std::env::temp_dir().join(format!("strmflow_rl_backoff_{}", Uuid::new_v4()));
        let strm_dir = tmp_dir.join("strm");
        std::fs::create_dir_all(&strm_dir).unwrap();
        let db = Database::open(&tmp_dir.join("rl.db")).unwrap();
        let hub = GoogleDriveHub::new("", 1000.0).unwrap();
        hub.set_test_drive_api_base(format!("http://{}", addr));

        let mut accts = Vec::new();
        for i in 0..3 {
            let acc = make_test_sa_account(&format!("rl_{}", i), &format!("p_{}", i), true);
            hub.seed_test_access_token(&acc.id, &format!("tok_{}", acc.id));
            accts.push(acc);
        }
        let coord = SyncCoordinator::new(db, hub, IntegrationDispatcher::new().unwrap());
        let read_pool = ResolvedReadPool {
            accounts: Arc::new(accts),
            pool_key: "pool_rl".into(),
            strategy: PoolScheduleStrategy::RoundRobin,
            cooldown_base_secs: 5,
        };

        let make_items = |prefix: &str, count: usize| -> Vec<PendingMetaDl> {
            (0..count)
                .map(|i| {
                    let fid = format!("{}_{}", prefix, i);
                    PendingMetaDl {
                        node: CloudNode {
                            id: fid.clone(),
                            drive_id: "drv_rl".into(),
                            parent_id: "p".into(),
                            name: format!("{}.nfo", fid),
                            mime_type: "application/xml".into(),
                            is_dir: false,
                            size: 16,
                            md5_checksum: String::new(),
                            modified_time: 100,
                            trashed: false,
                            shortcut_target_id: String::new(),
                            shortcut_target_mime: String::new(),
                        },
                        full_cp: format!("/MediaDrive/{}.nfo", fid),
                        rel_path: format!("{}.nfo", fid),
                        dst: strm_dir.join(format!("{}.nfo", fid)),
                        local_mount_root: String::new(),
                        use_local_mount: false,
                        is_overwrite: false,
                    }
                })
                .collect()
        };

        // 1. Account 0 returns 429; pool rotates to healthy accounts 1 & 2 and finishes all 6 files.
        let outcome = coord
            .run_concurrent_meta_downloads(
                make_items("rot", 6),
                "drv_rl",
                &read_pool,
                6,
                0,
                None,
                None,
            )
            .await;
        assert_eq!(outcome.downloaded, 6);
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);

        // 2. All accounts return 429; consecutive 429 errors trigger dynamic concurrency halving log.
        rl_state.fail_all_429.store(true, Ordering::Release);
        let outcome_rl = coord
            .run_concurrent_meta_downloads(
                make_items("all429", 6),
                "drv_rl",
                &read_pool,
                6,
                0,
                None,
                None,
            )
            .await;
        assert_eq!(outcome_rl.downloaded, 0);
        assert_eq!(outcome_rl.errors.len(), 6);
        let logs = coord.get_buffered_logs();
        assert!(
            logs.iter()
                .any(|l| l.scope == "SyncMeta" && l.message.contains("429")),
            "Expected dynamic 429 concurrency backoff warning log, got: {:?}",
            logs.iter().map(|l| &l.message).collect::<Vec<_>>()
        );

        server_handle.abort();
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_duplicate_meta_dst_deduplicates_downloads_and_writes_atomically() {
        use axum::{
            extract::{Path as AxumPath, State as AxumState},
            http::StatusCode,
            routing::get,
            Router,
        };

        #[derive(Clone)]
        struct DupMockState {
            download_calls: Arc<AtomicUsize>,
        }

        async fn handle_dup_dl(
            AxumState(st): AxumState<DupMockState>,
            AxumPath(file_id): AxumPath<String>,
        ) -> (StatusCode, String) {
            st.download_calls.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(25)).await;
            (StatusCode::OK, format!("<movie id=\"{}\">intact</movie>", file_id))
        }

        let mock_state = DupMockState {
            download_calls: Arc::new(AtomicUsize::new(0)),
        };
        let app = Router::new()
            .route("/files/:file_id", get(handle_dup_dl))
            .with_state(mock_state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let tmp_dir =
            std::env::temp_dir().join(format!("strmflow_dup_meta_dst_{}", Uuid::new_v4()));
        let strm_dir = tmp_dir.join("strm");
        let mount_dir = tmp_dir.join("mnt");
        std::fs::create_dir_all(&strm_dir).unwrap();
        std::fs::create_dir_all(&mount_dir).unwrap();

        let db = Database::open(&tmp_dir.join("dup.db")).unwrap();
        let hub = GoogleDriveHub::new("", 1000.0).unwrap();
        hub.set_test_drive_api_base(format!("http://{}", addr));

        let acc = make_test_sa_account("sa_dup", "proj_dup", true);
        db.upsert_account(&acc).await.unwrap();
        hub.seed_test_access_token(&acc.id, "tok_dup");

        let drive = DriveRecord {
            drive_id: "drv_dup".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "MediaDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 2,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        db.upsert_drive(&drive).await.unwrap();

        let coord = SyncCoordinator::new(db, hub, IntegrationDispatcher::new().unwrap());
        let mut task = make_test_meta_task(&drive.drive_id, &strm_dir, &mount_dir);
        task.num_threads = 4;
        let cfg = AppConfig::default();
        let overlay = StagedTreeOverlay::default();

        // Two distinct cloud metadata entries resolving to the exact same local dst path.
        let mk_dup_change = |fid: &str| ResolvedCloudChange {
            file_id: fid.into(),
            is_dir: false,
            old_path: None,
            new_path: Some("/MediaDrive/ShowDup/movie.nfo".into()),
            old_name: String::new(),
            old_parent_id: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(CloudNode {
                id: fid.into(),
                drive_id: drive.drive_id.clone(),
                parent_id: "p_dup".into(),
                name: "movie.nfo".into(),
                mime_type: "application/xml".into(),
                is_dir: false,
                size: 32,
                md5_checksum: String::new(),
                modified_time: 100,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            }),
            deleted_subtree_files: 0,
        };
        let changes = vec![mk_dup_change("meta_dup_1"), mk_dup_change("meta_dup_2")];

        // 1. Dry-run deduplicates duplicate dst candidates too.
        let (dry_stats, _) = coord
            .apply_changes_to_task(&task, &acc, &drive, &changes, &overlay, &cfg, "inc", true)
            .await
            .unwrap();
        assert_eq!(dry_stats.meta_downloaded, 1);
        assert_eq!(mock_state.download_calls.load(Ordering::SeqCst), 0);

        // 2. Real incremental sync downloads only once, writes atomically, and emits 1 event.
        let (stats, pd) = coord
            .apply_changes_to_task(&task, &acc, &drive, &changes, &overlay, &cfg, "inc", false)
            .await
            .unwrap();
        assert_eq!(mock_state.download_calls.load(Ordering::SeqCst), 1);
        assert_eq!(stats.meta_downloaded, 1);
        assert!(stats.errors.is_empty(), "{:?}", stats.errors);

        let dst_file = strm_dir.join("ShowDup").join("movie.nfo");
        assert_eq!(
            std::fs::read_to_string(&dst_file).unwrap(),
            "<movie id=\"meta_dup_1\">intact</movie>"
        );
        // No leftover temp files in dst.parent()
        let siblings: Vec<String> = std::fs::read_dir(dst_file.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(siblings, vec!["movie.nfo".to_string()]);

        let pd = pd.expect("pending downstream must be present");
        assert_eq!(pd.downstream_events.len(), 1);
        assert_eq!(pd.downstream_events[0].media_kind, "metadata");
        assert_eq!(
            pd.downstream_events[0].local_path,
            dst_file.to_string_lossy()
        );

        // 3. Direct call to run_concurrent_meta_downloads also defensively deduplicates duplicate dsts.
        mock_state.download_calls.store(0, Ordering::SeqCst);
        let direct_dst = strm_dir.join("ShowDirect").join("poster.nfo");
        let read_pool = ResolvedReadPool {
            accounts: Arc::new(vec![acc.clone()]),
            pool_key: "pool_dup".into(),
            strategy: PoolScheduleStrategy::RoundRobin,
            cooldown_base_secs: 5,
        };
        let mk_pending = |fid: &str| PendingMetaDl {
            node: CloudNode {
                id: fid.into(),
                drive_id: drive.drive_id.clone(),
                parent_id: "p_dup".into(),
                name: "poster.nfo".into(),
                mime_type: "application/xml".into(),
                is_dir: false,
                size: 32,
                md5_checksum: String::new(),
                modified_time: 100,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            },
            full_cp: "/MediaDrive/ShowDirect/poster.nfo".into(),
            rel_path: "ShowDirect/poster.nfo".into(),
            dst: direct_dst.clone(),
            local_mount_root: String::new(),
            use_local_mount: false,
            is_overwrite: false,
        };
        let direct_outcome = coord
            .run_concurrent_meta_downloads(
                vec![mk_pending("direct_1"), mk_pending("direct_2")],
                &drive.drive_id,
                &read_pool,
                4,
                0,
                None,
                None,
            )
            .await;
        assert_eq!(mock_state.download_calls.load(Ordering::SeqCst), 1);
        assert_eq!(direct_outcome.downloaded, 1);
        assert!(direct_outcome.errors.is_empty(), "{:?}", direct_outcome.errors);
        assert_eq!(direct_outcome.events.len(), 2);
        assert!(direct_outcome.events[0].is_some());
        assert!(direct_outcome.events[1].is_none());
        assert_eq!(
            std::fs::read_to_string(&direct_dst).unwrap(),
            "<movie id=\"direct_1\">intact</movie>"
        );

        server_handle.abort();
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_shutdown_drain_cancels_active_jobs_and_waits_for_workflows() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("drain_test.db")).unwrap();
        let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);

        // 1. Cooperative cancellation + workflow completion drains cleanly before timeout.
        let guard = coord.begin_job("task_sync", "t1", "Task 1", "Sync", "Running");
        let ctrl = guard.control();
        assert!(coord.try_mark_workflow_running("wf-drain-1"));
        assert!(coord.has_active_work());

        let coord_bg = coord.clone();
        let worker = tokio::spawn(async move {
            ctrl.cancelled().await;
            drop(guard);
            coord_bg.unmark_workflow_running("wf-drain-1");
        });

        let drained = coord.shutdown_drain(Duration::from_secs(2)).await;
        assert!(drained, "shutdown_drain should succeed once cooperative worker exits");
        assert!(!coord.has_active_work());
        worker.await.unwrap();

        // 2. If a job refuses to exit, shutdown_drain returns false after bounded timeout.
        let _stuck_guard = coord.begin_job("task_sync", "t2", "Task 2", "Sync", "Stuck");
        assert!(coord.has_active_work());
        let drained_stuck = coord.shutdown_drain(Duration::from_millis(50)).await;
        assert!(
            !drained_stuck,
            "shutdown_drain must respect bounded timeout when a job does not exit"
        );
        assert!(
            _stuck_guard.control().is_cancelled(),
            "stuck job should still have been signalled for cancellation"
        );
    }

    #[tokio::test]
    async fn test_dispatch_pending_downstream_runs_stages_concurrently() {
        use axum::{http::StatusCode, routing::post, Router};
        use std::sync::atomic::{AtomicUsize, Ordering};

        let emby_hits = Arc::new(AtomicUsize::new(0));
        let webhook_hits = Arc::new(AtomicUsize::new(0));
        let notify_hits = Arc::new(AtomicUsize::new(0));

        let app = Router::new()
            .route(
                "/emby/Library/Media/Updated",
                post({
                    let h = emby_hits.clone();
                    move || async move {
                        tokio::time::sleep(Duration::from_millis(180)).await;
                        h.fetch_add(1, Ordering::SeqCst);
                        StatusCode::NO_CONTENT
                    }
                }),
            )
            .route(
                "/webhook",
                post({
                    let h = webhook_hits.clone();
                    move || async move {
                        tokio::time::sleep(Duration::from_millis(180)).await;
                        h.fetch_add(1, Ordering::SeqCst);
                        StatusCode::OK
                    }
                }),
            )
            .route(
                "/notify",
                post({
                    let h = notify_hits.clone();
                    move || async move {
                        tokio::time::sleep(Duration::from_millis(180)).await;
                        h.fetch_add(1, Ordering::SeqCst);
                        StatusCode::OK
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let base_url = format!("http://{}", addr);

        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_dispatch_concurrent_{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let mut cfg = AppConfig::default();
        cfg.emby_servers.push(EmbyServerConfig {
            id: "e1".into(),
            name: "EmbyMain".into(),
            enabled: true,
            host: base_url.clone(),
            public_host: String::new(),
            api_key: "key".into(),
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            time_delay: 0,
            path_mappings: vec![],
        });
        cfg.outbound_webhooks.push(OutboundWebhookConfig {
            id: "w1".into(),
            name: "HookMain".into(),
            enabled: true,
            url: format!("{}/webhook", base_url),
            format: WebhookFormat::NativeJson,
            custom_body_template: String::new(),
            secret: String::new(),
            clear_secret: false,
            headers: HashMap::new(),
            timeout_seconds: 10,
            notify_unmatched: true,
            expand_folder_delete: false,
            regex_mappings: vec![],
            path_mappings: vec![],
        });
        cfg.custom_notify.enabled = true;
        cfg.custom_notify.name = "NotifyMain".into();
        cfg.custom_notify.url = format!("{}/notify", base_url);

        let item = PendingTaskDownstream {
            cfg,
            task_name: "TaskConcurrent".into(),
            drive_id: "drv-1".into(),
            protected_roots: vec!["/strm/Movies".into()],
            downstream_events: vec![DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: "/Drive/Movies/Demo (2026)/Demo.mkv".into(),
                local_path: "/strm/Movies/Demo (2026)/Demo.strm".into(),
                file_size: 1024,
            }],
            summary_title: "同步完成".into(),
            broadcast_event: "sync_task".into(),
            broadcast_title: "StrmFlow 同步报告".into(),
            stats: SyncExecutionStats {
                task_id: "t1".into(),
                task_name: "TaskConcurrent".into(),
                mode: "incremental".into(),
                duration_ms: 42,
                strm_created: 1,
                ..Default::default()
            },
            extra_broadcasts: Vec::new(),
        };

        let t0 = Instant::now();
        coord.dispatch_pending_downstream(vec![item]).await;
        let elapsed = t0.elapsed();

        server_handle.abort();

        assert!(
            elapsed < Duration::from_millis(380),
            "post-sync Emby, webhook, and notification stages (180ms each) must run concurrently (<380ms), took {:?}",
            elapsed
        );
        assert_eq!(emby_hits.load(Ordering::SeqCst), 1);
        assert_eq!(webhook_hits.load(Ordering::SeqCst), 1);
        assert_eq!(notify_hits.load(Ordering::SeqCst), 1);

        let logs: Vec<_> = coord.log_ring.lock().iter().cloned().collect();
        let emby_pos = logs.iter().position(|l| l.scope == "Emby").expect("Emby log emitted");
        let webhook_pos = logs.iter().position(|l| l.scope == "Webhook").expect("Webhook log emitted");
        assert!(
            emby_pos < webhook_pos,
            "Emby logs must be emitted before Webhook logs"
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn test_drive_locks_mutual_exclusion_and_cross_drive_parallelism() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_drive_locks_test_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        // 1. Mutual exclusion for the same drive_id.
        let active_same = Arc::new(AtomicUsize::new(0));
        let max_same = Arc::new(AtomicUsize::new(0));
        let start_barrier = Arc::new(tokio::sync::Barrier::new(8));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let c = coord.clone();
            let active = active_same.clone();
            let max_seen = max_same.clone();
            let barrier = start_barrier.clone();
            handles.push(tokio::spawn(async move {
                barrier.wait().await;
                let lock = c.lock_for_drive("drv_same");
                let _guard = lock.lock().await;
                let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                max_seen.fetch_max(now, Ordering::SeqCst);
                tokio::task::yield_now().await;
                active.fetch_sub(1, Ordering::SeqCst);
            }));
        }
        for h in handles {
            h.await.unwrap();
        }
        assert_eq!(
            max_same.load(Ordering::SeqCst),
            1,
            "same drive_id must never overlap inside lock_for_drive"
        );

        // 2. Different drives must acquire independently in parallel.
        let parallel_barrier = Arc::new(tokio::sync::Barrier::new(2));
        let c1 = coord.clone();
        let b1 = parallel_barrier.clone();
        let h1 = tokio::spawn(async move {
            let lock = c1.lock_for_drive("drv_alpha");
            let _guard = lock.lock().await;
            b1.wait().await;
        });
        let c2 = coord.clone();
        let b2 = parallel_barrier.clone();
        let h2 = tokio::spawn(async move {
            let lock = c2.lock_for_drive("drv_beta");
            let _guard = lock.lock().await;
            b2.wait().await;
        });
        tokio::time::timeout(Duration::from_secs(3), async {
            h1.await.unwrap();
            h2.await.unwrap();
        })
        .await
        .expect("locks for distinct drives must not block each other");

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_approve_pending_batch_waits_for_drive_lock() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_approve_lock_test_{}",
            Uuid::new_v4().simple()
        ));
        let strm_dir = tmp_dir.join("strm");
        std::fs::create_dir_all(&strm_dir).unwrap();
        let strm_file = strm_dir.join("Movie.strm");
        std::fs::write(&strm_file, "/mnt/media/Movie.mkv").unwrap();

        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let task = SyncTask {
            id: "task_approve_1".into(),
            name: "ApproveTask".into(),
            enabled: true,
            drive_id: "drv_approve_lock".into(),
            cloud_monitor_path: "/Drive/Movies".into(),
            cloud_monitor_folder_id: "dir_movies".into(),
            local_mount_root: String::new(),
            strm_output_dir: strm_dir.to_string_lossy().to_string(),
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
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: ".nfo".into(),
            enable_paired_orphan_gc: false,
            protect_subtitles_on_delete: false,
            clean_empty_folders: false,
            direct_folder_delete_fastpath: false,
            circuit_breaker_enabled: false,
            max_delete_count: 200,
            max_delete_ratio: 0.5,
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_task(&task).await.unwrap();

        let batch = PendingApprovalBatch {
            id: "batch_lock_1".into(),
            task_id: task.id.clone(),
            task_name: task.name.clone(),
            created_at: Utc::now(),
            reason: "circuit breaker test".into(),
            delete_strm_paths: vec![strm_file.to_string_lossy().to_string()],
            delete_folder_paths: vec![],
        };
        db.save_pending_approval(&batch).await.unwrap();

        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        // Hold the drive lock simulating an active sync job.
        let drive_lock = coord.lock_for_drive("drv_approve_lock");
        let drive_guard = drive_lock.lock_owned().await;

        let c = coord.clone();
        let mut approve_handle =
            tokio::spawn(async move { c.approve_pending_batch("batch_lock_1").await });

        // Give the spawned approval task time to take the batch and block on lock_for_drive.
        let timed_out =
            tokio::time::timeout(Duration::from_millis(80), &mut approve_handle).await;
        assert!(
            timed_out.is_err(),
            "approve_pending_batch must wait while lock_for_drive is held"
        );
        assert!(
            strm_file.exists(),
            "local STRM file must not be deleted before drive lock is released"
        );

        // Release the drive lock and confirm approve_pending_batch completes and deletes the file.
        drop(drive_guard);
        let stats = tokio::time::timeout(Duration::from_secs(3), approve_handle)
            .await
            .expect("approve_pending_batch must complete after drive lock release")
            .unwrap()
            .unwrap();
        assert_eq!(stats.strm_deleted, 1);
        assert!(
            !strm_file.exists(),
            "local STRM file must be deleted once drive lock is released"
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn test_unified_job_state_concurrent_stress_no_deadlock_or_orphans() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_job_stress_test_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        // Silence noisy log output during high-frequency stress test.
        let mut cfg = db.load_config().unwrap();
        cfg.logging.log_level = "quiet".into();
        db.save_config(&cfg).await.unwrap();

        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let done = Arc::new(AtomicBool::new(false));
        let barrier = Arc::new(tokio::sync::Barrier::new(10));

        // 4 job-lifecycle worker tasks: begin_job, update progress, and drop ActiveJobGuard rapidly.
        let mut workers = Vec::new();
        for w in 0..4usize {
            let c = coord.clone();
            let b = barrier.clone();
            workers.push(tokio::spawn(async move {
                b.wait().await;
                for i in 0..80usize {
                    let target = format!("drv_{}_{}", w, i % 4);
                    let guard = c.begin_job("tree_pull", &target, &target, "拉取", "init");
                    let jid = guard.id().to_string();
                    c.update_job_progress(&jid, "step1", i, Some(100));
                    if i % 3 == 0 {
                        let _ = c.pause_job(&jid);
                        let _ = c.resume_job(&jid);
                    }
                    if i % 5 == 0 {
                        let _ = c.cancel_job(&jid);
                    }
                    tokio::task::yield_now().await;
                    drop(guard);
                }
            }));
        }

        // 4 controller tasks: concurrently list_active_jobs and call pause/resume/cancel on observed IDs.
        let mut controllers = Vec::new();
        for t in 0..4usize {
            let c = coord.clone();
            let b = barrier.clone();
            let done_flag = done.clone();
            controllers.push(tokio::spawn(async move {
                b.wait().await;
                while !done_flag.load(Ordering::Acquire) {
                    let active = c.list_active_jobs();
                    for job in active {
                        let _ = c.get_job_control(&job.id);
                        match t % 3 {
                            0 => {
                                let _ = c.pause_job(&job.id);
                            }
                            1 => {
                                let _ = c.resume_job(&job.id);
                            }
                            _ => {
                                let _ = c.cancel_job(&job.id);
                            }
                        }
                    }
                    tokio::task::yield_now().await;
                }
            }));
        }

        // 2 pure-reader tasks continuously listing active jobs and checking invariants.
        let mut readers = Vec::new();
        for _ in 0..2usize {
            let c = coord.clone();
            let b = barrier.clone();
            let done_flag = done.clone();
            readers.push(tokio::spawn(async move {
                b.wait().await;
                while !done_flag.load(Ordering::Acquire) {
                    let _ = c.list_active_jobs();
                    let _ = c.has_active_job("tree_pull", "drv_0_0");
                    tokio::task::yield_now().await;
                }
            }));
        }

        tokio::time::timeout(Duration::from_secs(10), async {
            for w in workers {
                w.await.unwrap();
            }
            done.store(true, Ordering::Release);
            for ctrl in controllers {
                ctrl.await.unwrap();
            }
            for r in readers {
                r.await.unwrap();
            }
        })
        .await
        .expect("concurrent job state stress test must not deadlock");

        assert!(
            coord.list_active_jobs().is_empty(),
            "no active jobs may remain after all ActiveJobGuards drop"
        );
        assert!(
            coord.active_jobs.lock().controls.is_empty(),
            "no orphaned JobControl entries may remain after all ActiveJobGuards drop"
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn test_adaptive_slot_limiter_cap_backoff_cancellation_and_panic() {
        // 1. Concurrency cap enforcement (never exceeds cap, and utilizes full cap).
        let limiter = AdaptiveSlotLimiter::new(4);
        let ctrl = Arc::new(JobControl::new());
        let max_inflight = Arc::new(AtomicUsize::new(0));
        let full_cap_barrier = Arc::new(tokio::sync::Barrier::new(4));

        // First 4 tasks synchronize at full capacity; remaining 8 must wait for slots.
        let mut handles = Vec::new();
        for idx in 0..12usize {
            let lim = limiter.clone();
            let c = ctrl.clone();
            let max_seen = max_inflight.clone();
            let bar = full_cap_barrier.clone();
            handles.push(tokio::spawn(async move {
                let guard = lim.acquire(&c).await.expect("slot must be acquired");
                let cur = lim.inflight();
                assert!(cur <= 4, "inflight {} exceeded cap 4", cur);
                max_seen.fetch_max(cur, Ordering::SeqCst);
                if idx < 4 {
                    let _ = tokio::time::timeout(Duration::from_secs(2), bar.wait()).await;
                } else {
                    tokio::task::yield_now().await;
                }
                drop(guard);
            }));
        }
        for h in handles {
            h.await.unwrap();
        }
        assert_eq!(limiter.inflight(), 0);
        assert!(max_inflight.load(Ordering::SeqCst) <= 4);

        // 2. 429 backoff reduction and success streak reset.
        let backoff_lim = AdaptiveSlotLimiter::new(8);
        assert_eq!(backoff_lim.current_cap(), 8);
        assert_eq!(backoff_lim.record_rate_limit(), None); // streak = 1
        backoff_lim.record_success(); // streak reset to 0
        assert_eq!(backoff_lim.record_rate_limit(), None); // streak = 1
        assert_eq!(backoff_lim.record_rate_limit(), Some((8, 4))); // streak = 2 -> halved
        assert_eq!(backoff_lim.current_cap(), 4);
        assert_eq!(backoff_lim.record_rate_limit(), None); // streak = 1
        assert_eq!(backoff_lim.record_rate_limit(), Some((4, 2))); // streak = 2 -> floor 2
        assert_eq!(backoff_lim.current_cap(), 2);
        assert_eq!(backoff_lim.record_rate_limit(), None);
        assert_eq!(backoff_lim.record_rate_limit(), None); // stays at floor 2
        assert_eq!(backoff_lim.current_cap(), 2);

        // 3. Cancellation while parked waiting for a slot returns None immediately.
        let cancel_ctrl = Arc::new(JobControl::new());
        let g1 = backoff_lim.acquire(&cancel_ctrl).await.unwrap();
        let g2 = backoff_lim.acquire(&cancel_ctrl).await.unwrap();
        assert_eq!(backoff_lim.inflight(), 2);

        let lim_wait = backoff_lim.clone();
        let ctrl_wait = cancel_ctrl.clone();
        let waiter = tokio::spawn(async move { lim_wait.acquire(&ctrl_wait).await });
        tokio::task::yield_now().await;
        cancel_ctrl.cancel();
        let waiter_res = tokio::time::timeout(Duration::from_secs(2), waiter)
            .await
            .expect("cancelled waiter must wake promptly")
            .unwrap();
        assert!(waiter_res.is_none());
        drop(g1);
        drop(g2);
        assert_eq!(backoff_lim.inflight(), 0);

        // 4. Task abort (cancellation) while holding SlotGuard releases the slot.
        let fresh_ctrl = Arc::new(JobControl::new());
        let single_lim = AdaptiveSlotLimiter::new(1);
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let lim_abort = single_lim.clone();
        let ctrl_abort = fresh_ctrl.clone();
        let abort_handle = tokio::spawn(async move {
            let _guard = lim_abort.acquire(&ctrl_abort).await.unwrap();
            let _ = tx.send(());
            std::future::pending::<()>().await;
        });
        rx.await.unwrap();
        assert_eq!(single_lim.inflight(), 1);
        abort_handle.abort();
        let _ = abort_handle.await;
        assert_eq!(
            single_lim.inflight(),
            0,
            "aborting a task holding SlotGuard must release the slot"
        );

        // 5. Task panic while holding SlotGuard releases the slot.
        let lim_panic = single_lim.clone();
        let ctrl_panic = fresh_ctrl.clone();
        let panic_handle = tokio::spawn(async move {
            let _guard = lim_panic.acquire(&ctrl_panic).await.unwrap();
            panic!("simulated worker panic while holding SlotGuard");
        });
        let join_err = panic_handle.await.unwrap_err();
        assert!(join_err.is_panic());
        assert_eq!(
            single_lim.inflight(),
            0,
            "panicking while holding SlotGuard must release the slot"
        );
        // Confirm a subsequent acquire succeeds immediately.
        let recovered = tokio::time::timeout(Duration::from_secs(1), single_lim.acquire(&fresh_ctrl))
            .await
            .expect("slot must be reacquirable after panic")
            .expect("acquire must succeed");
        assert_eq!(single_lim.inflight(), 1);
        drop(recovered);
        assert_eq!(single_lim.inflight(), 0);
    }

    fn make_test_sa_account_with_token_uri(id: &str, token_uri: String) -> GoogleAccount {
        use rsa::pkcs8::EncodePrivateKey;
        let mut rng = rand::thread_rng();
        let priv_key = rsa::RsaPrivateKey::new(&mut rng, 2048).expect("generate test RSA key");
        let pem = priv_key
            .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
            .expect("encode PKCS8 PEM")
            .to_string();
        GoogleAccount {
            id: id.into(),
            name: id.into(),
            email: format!("{}@test-project.iam.gserviceaccount.com", id),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: pem,
            sa_project_id: "test-project".into(),
            sa_token_uri: token_uri,
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        }
    }

    async fn spawn_barrier_http_server(
    ) -> (String, Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let entered_srv = entered.clone();
        let release_srv = release.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let entered_req = entered_srv.clone();
                let release_req = release_srv.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let _ = stream.read(&mut buf).await;
                    entered_req.notify_waiters();
                    release_req.notified().await;
                    let body = r#"{"error":"mock_abort"}"#;
                    let resp = format!(
                        "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        (format!("http://{}", addr), entered, release)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn test_full_sync_releases_drive_lock_for_dedupe_snapshot_and_emby_webhook() {
        use axum::body::Body;
        use axum::http::{header, Request, StatusCode};
        use tower::ServiceExt;

        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_full_sync_conc_test_{}",
            Uuid::new_v4().simple()
        ));
        let strm_dir = tmp_dir.join("strm");
        std::fs::create_dir_all(&strm_dir).unwrap();
        let webhook_target = strm_dir.join("OldMovie.strm");
        std::fs::write(&webhook_target, "/mnt/media/OldMovie.mkv").unwrap();

        let (base_url, entered, release) = spawn_barrier_http_server().await;
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();

        let mut cfg = db.load_config().unwrap();
        cfg.emby_webhook.callback_secret = "test_secret_123".into();
        cfg.emby_webhook.sync_delete_enabled = true;
        db.save_config(&cfg).await.unwrap();

        let acc = make_test_sa_account_with_token_uri("sa_full_conc", String::new());
        db.upsert_account(&acc).await.unwrap();

        let drive = DriveRecord {
            drive_id: "drv_full_conc".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "ConcDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_100".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 2,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        let nodes = vec![
            CloudNode {
                id: "dir_movies".into(),
                drive_id: "drv_full_conc".into(),
                parent_id: "drv_full_conc".into(),
                name: "Movies".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "file_meta_1".into(),
                drive_id: "drv_full_conc".into(),
                parent_id: "dir_movies".into(),
                name: "Movie.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 128,
                md5_checksum: "abc123".into(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ];
        db.upsert_drive(&drive).await.unwrap();
        db.replace_drive_tree(&drive, &nodes).await.unwrap();

        let task = SyncTask {
            id: "task_full_conc".into(),
            name: "FullConcTask".into(),
            enabled: true,
            drive_id: "drv_full_conc".into(),
            cloud_monitor_path: "/ConcDrive/Movies".into(),
            cloud_monitor_folder_id: "dir_movies".into(),
            local_mount_root: String::new(),
            strm_output_dir: strm_dir.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 1,
            meta_download_cap: 1,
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
            download_missing_meta: true,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: ".nfo".into(),
            enable_paired_orphan_gc: false,
            protect_subtitles_on_delete: false,
            clean_empty_folders: false,
            direct_folder_delete_fastpath: false,
            circuit_breaker_enabled: false,
            max_delete_count: 200,
            max_delete_ratio: 0.5,
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_task(&task).await.unwrap();

        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 20.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        coord
            .gdrive
            .set_test_token_uri_override(format!("{}/token", base_url));

        let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let api_state = crate::api::ApiState {
            coord: coord.clone(),
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            allowed_local_roots: Vec::new(),
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(crate::api::LoginRateLimiter::new())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(
                crate::api::LOGIN_VERIFY_CONCURRENCY,
            )),
            metrics_handle: crate::metrics::install_prometheus_recorder().unwrap(),
            metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
            import_root: tmp_dir.clone(),
            sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
                crate::api::SYNC_ALL_INCREMENTAL_CONCURRENCY,
            )),
            workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
                crate::api::WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
            )),
            blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(
                crate::api::BLOCKING_FS_CONCURRENCY,
            )),
            shutdown_rx,
        };
        let app = crate::api::build_router(api_state);

        // Start full sync; wait until it blocks inside the metadata download HTTP transfer.
        let entered_wait = entered.notified();
        let coord_bg = coord.clone();
        let full_sync_handle = tokio::spawn(async move {
            coord_bg
                .run_task_full_sync_core(
                    "task_full_conc",
                    SyncTriggerMode::FullTree,
                    false,
                    false,
                    DuplicateStrmPolicy::Skip,
                    Some("TreeRebuildReconcile"),
                    true,
                    None,
                )
                .await
        });

        tokio::time::timeout(Duration::from_secs(5), entered_wait)
            .await
            .expect("full sync must reach metadata transfer network call");

        // 1. Dedupe-style snapshot under `drive_locks` MUST complete promptly while full sync is mid-transfer,
        //    while `strm_dir_locks` MUST be held to serialize concurrent local disk writers on `strm_dir`.
        assert!(
            coord.try_lock_strm_dir(&strm_dir).is_none(),
            "strm_dir_locks must be held during full sync to prevent concurrent local FS races"
        );
        let dedupe_nodes = tokio::time::timeout(Duration::from_millis(200), async {
            let lock = coord.lock_for_drive("drv_full_conc");
            let _guard = lock.lock().await;
            db.list_all_drive_nodes("drv_full_conc").await.unwrap()
        })
        .await
        .expect("dedupe snapshot must acquire drive_locks immediately during full sync transfer");
        assert_eq!(dedupe_nodes.len(), 3);

        // 2. Emby `library.deleted` webhook MUST complete promptly and delete the confined STRM file.
        let webhook_payload = serde_json::json!({
            "Event": "library.deleted",
            "Item": {
                "Name": "OldMovie",
                "Path": webhook_target.to_string_lossy().to_string()
            }
        });
        let resp = tokio::time::timeout(
            Duration::from_millis(500),
            app.oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/webhook/emby?token=test_secret_123")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(webhook_payload.to_string()))
                    .unwrap(),
            ),
        )
        .await
        .expect("Emby delete webhook must complete promptly during full sync")
        .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(
            !webhook_target.exists(),
            "Emby delete webhook must delete the confined STRM file while full sync is running"
        );

        // Release the mock HTTP server barrier so full sync finishes cleanly.
        release.notify_waiters();
        let _ = tokio::time::timeout(Duration::from_secs(5), full_sync_handle)
            .await
            .expect("full sync must complete after barrier release")
            .unwrap()
            .unwrap();

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_incremental_sync_releases_drive_lock_during_fetch_while_holding_inc_lock() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_inc_lock_narrow_test_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let (base_url, entered, release) = spawn_barrier_http_server().await;
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();

        let acc = make_test_sa_account_with_token_uri("sa_inc_narrow", String::new());
        db.upsert_account(&acc).await.unwrap();
        let drive = DriveRecord {
            drive_id: "drv_inc_narrow".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "IncNarrowDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_100".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 1,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        db.upsert_drive(&drive).await.unwrap();

        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 20.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        coord
            .gdrive
            .set_test_token_uri_override(format!("{}/token", base_url));

        let entered_wait = entered.notified();
        let coord_bg = coord.clone();
        let inc_handle = tokio::spawn(async move {
            coord_bg
                .run_drive_incremental_sync_with_job(
                    "drv_inc_narrow",
                    "RealtimeWebhook",
                    false,
                    None,
                    None,
                )
                .await
        });

        tokio::time::timeout(Duration::from_secs(5), entered_wait)
            .await
            .expect("incremental sync must reach cloud fetch network call");

        assert!(
            coord.lock_for_drive("drv_inc_narrow").try_lock().is_ok(),
            "drive_locks must NOT be held during fetch_incremental_changes_with_progress"
        );
        assert!(
            coord
                .incremental_lock_for_drive("drv_inc_narrow")
                .try_lock()
                .is_err(),
            "drive_incremental_locks must be held to serialize overlapping incremental syncs"
        );

        release.notify_waiters();
        let _ = tokio::time::timeout(Duration::from_secs(45), inc_handle)
            .await
            .expect("incremental sync must exit after barrier release")
            .unwrap();

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_commit_tree_pull_window_cas_prevents_regression_and_commits_on_match() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_tree_pull_cas_test_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();

        let drive = DriveRecord {
            drive_id: "drv_pull_cas".into(),
            account_id: "acc_pull_cas".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "PullCasDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_200".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 1,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        let root_dir = CloudNode {
            id: "dir_movies".into(),
            drive_id: "drv_pull_cas".into(),
            parent_id: "drv_pull_cas".into(),
            name: "Movies".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        db.upsert_drive(&drive).await.unwrap();
        db.replace_drive_tree(&drive, &[root_dir]).await.unwrap();

        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let window_change = DriveChangeEntry {
            file_id: "file_win_1".into(),
            removed_or_trashed: false,
            node: Some(CloudNode {
                id: "file_win_1".into(),
                drive_id: "drv_pull_cas".into(),
                parent_id: "dir_movies".into(),
                name: "Window.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024,
                md5_checksum: "md5win".into(),
                modified_time: 1500,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
        };

        let lock = coord.lock_for_drive("drv_pull_cas");
        let _guard = lock.lock().await;

        // 1. Mismatch: DB cursor already advanced to `tok_200` during unlocked Phase 2b.
        //    Committing a stale window from `tok_100 -> tok_150` must be skipped without regressing token.
        let skipped = coord
            .commit_tree_pull_window_locked(
                drive.clone(),
                Instant::now(),
                "tok_100".into(),
                false,
                Ok(("tok_150".into(), vec![window_change.clone()])),
            )
            .await
            .unwrap();
        assert_eq!(skipped.window_change_count, 0);
        assert_eq!(skipped.drive.start_page_token, "tok_200");
        assert!(db.get_node("file_win_1").await.unwrap().is_none());

        // 2. Match: DB cursor matches `tok_200`, so window change is committed and token advances to `tok_250`.
        let committed = coord
            .commit_tree_pull_window_locked(
                drive,
                Instant::now(),
                "tok_200".into(),
                false,
                Ok(("tok_250".into(), vec![window_change])),
            )
            .await
            .unwrap();
        assert_eq!(committed.window_change_count, 1);
        assert_eq!(committed.drive.start_page_token, "tok_250");
        assert!(db.get_node("file_win_1").await.unwrap().is_some());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_reconcile_tree_rebuild_window_no_split_brain_on_failure_and_atomic_commit_on_success() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_rec_nosb_test_{}",
            Uuid::new_v4().simple()
        ));
        let mount_dir = tmp_dir.join("mount");
        let valid_strm_dir = tmp_dir.join("strm_ok");
        let blocking_file = tmp_dir.join("not_a_dir");
        std::fs::create_dir_all(&mount_dir).unwrap();
        std::fs::create_dir_all(&valid_strm_dir).unwrap();
        std::fs::write(&blocking_file, "blocker").unwrap();
        std::fs::write(valid_strm_dir.join("Old.strm"), "/mount/Movies/Old.mkv").unwrap();

        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let cfg = AppConfig::default();
        db.save_config(&cfg).await.unwrap();
        db.upsert_account(&make_test_sa_account("acc_nosb", "proj-nosb", true))
            .await
            .unwrap();

        let drive = DriveRecord {
            drive_id: "drv_nosb".into(),
            drive_name: "NoSbDrive".into(),
            account_id: "acc_nosb".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            remark: String::new(),
            is_team_drive: false,
            start_page_token: "tok_100".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            total_nodes: 3,
        };
        let initial_nodes = vec![
            CloudNode {
                id: "drv_nosb".into(),
                drive_id: "drv_nosb".into(),
                parent_id: String::new(),
                name: "NoSbDrive".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "dir_movies".into(),
                drive_id: "drv_nosb".into(),
                parent_id: "drv_nosb".into(),
                name: "Movies".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "file_old".into(),
                drive_id: "drv_nosb".into(),
                parent_id: "dir_movies".into(),
                name: "Old.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024,
                md5_checksum: "md5old".into(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ];
        db.upsert_drive(&drive).await.unwrap();
        db.replace_drive_tree(&drive, &initial_nodes).await.unwrap();

        let mk_task = |id: &str, out_dir: &std::path::Path| SyncTask {
            id: id.into(),
            name: id.into(),
            enabled: true,
            drive_id: "drv_nosb".into(),
            cloud_monitor_path: "/NoSbDrive/Movies".into(),
            cloud_monitor_folder_id: "dir_movies".into(),
            local_mount_root: mount_dir.to_string_lossy().to_string(),
            strm_output_dir: out_dir.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: true,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 4,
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
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: ".nfo".into(),
            enable_paired_orphan_gc: false,
            protect_subtitles_on_delete: false,
            clean_empty_folders: false,
            direct_folder_delete_fastpath: false,
            circuit_breaker_enabled: false,
            max_delete_count: 200,
            max_delete_ratio: 0.5,
            last_run_at: None,
            last_status: String::new(),
        };

        let failing_task = mk_task("task_nosb_fail", &blocking_file);
        let ok_task = mk_task("task_nosb_ok", &valid_strm_dir);
        db.upsert_task(&failing_task).await.unwrap();
        db.upsert_task(&ok_task).await.unwrap();

        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let deferred = vec![
            DriveChangeEntry {
                file_id: "file_new".into(),
                removed_or_trashed: false,
                node: Some(CloudNode {
                    id: "file_new".into(),
                    drive_id: "drv_nosb".into(),
                    parent_id: "dir_movies".into(),
                    name: "New.mkv".into(),
                    mime_type: "video/x-matroska".into(),
                    is_dir: false,
                    size: 2048,
                    md5_checksum: "md5new".into(),
                    modified_time: 2000,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                }),
            },
            DriveChangeEntry {
                file_id: "file_old".into(),
                removed_or_trashed: true,
                node: None,
            },
        ];

        // 1. Failing task: neither `gd_nodes` nor `start_page_token` is mutated (ZERO SQLite split-brain).
        let (all_ok_fail, _) = coord
            .reconcile_tree_rebuild_window(
                "drv_nosb",
                "NoSbDrive",
                "tok_100",
                deferred.clone(),
                Some("tok_150"),
                vec![failing_task],
                &cfg,
                true,
            )
            .await
            .unwrap();
        assert!(!all_ok_fail);
        assert!(
            db.get_node("file_new").await.unwrap().is_none(),
            "gd_nodes must NOT be mutated to T_win while start_page_token stays at T_0"
        );
        assert!(
            db.get_node("file_old").await.unwrap().is_some(),
            "gd_nodes must remain consistent at T_0 when reconcile fails"
        );
        assert_eq!(
            db.get_drive("drv_nosb").await.unwrap().unwrap().start_page_token,
            "tok_100"
        );

        // 2. Healthy task: reconciles local disk against in-memory overlay, then atomically commits
        //    BOTH `gd_nodes` AND `start_page_token = tok_150` together.
        let (all_ok_pass, _) = coord
            .reconcile_tree_rebuild_window(
                "drv_nosb",
                "NoSbDrive",
                "tok_100",
                deferred,
                Some("tok_150"),
                vec![ok_task],
                &cfg,
                true,
            )
            .await
            .unwrap();
        assert!(all_ok_pass);
        assert!(valid_strm_dir.join("New.strm").exists());
        assert!(!valid_strm_dir.join("Old.strm").exists());
        assert!(db.get_node("file_new").await.unwrap().is_some());
        assert!(db.get_node("file_old").await.unwrap().is_none());
        assert_eq!(
            db.get_drive("drv_nosb").await.unwrap().unwrap().start_page_token,
            "tok_150"
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_approve_pending_batch_serializes_on_strm_dir_lock_while_keeping_drive_lock_free() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_approve_fs_lock_test_{}",
            Uuid::new_v4().simple()
        ));
        let strm_dir = tmp_dir.join("strm");
        std::fs::create_dir_all(&strm_dir).unwrap();
        let target = strm_dir.join("ToDelete.strm");
        std::fs::write(&target, "/mount/ToDelete.mkv").unwrap();

        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let task = SyncTask {
            id: "task_appr_fs".into(),
            name: "ApprFsTask".into(),
            enabled: true,
            drive_id: "drv_appr_fs".into(),
            cloud_monitor_path: "/ApprFs/Movies".into(),
            cloud_monitor_folder_id: String::new(),
            local_mount_root: tmp_dir.to_string_lossy().to_string(),
            strm_output_dir: strm_dir.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: true,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 4,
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
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: ".nfo".into(),
            enable_paired_orphan_gc: false,
            protect_subtitles_on_delete: false,
            clean_empty_folders: false,
            direct_folder_delete_fastpath: false,
            circuit_breaker_enabled: false,
            max_delete_count: 200,
            max_delete_ratio: 0.5,
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_task(&task).await.unwrap();
        let batch = PendingApprovalBatch {
            id: "batch_fs_1".into(),
            task_id: task.id.clone(),
            task_name: task.name.clone(),
            created_at: Utc::now(),
            reason: "test fs lock".into(),
            delete_strm_paths: vec![target.to_string_lossy().to_string()],
            delete_folder_paths: vec![],
        };
        db.save_pending_approval(&batch).await.unwrap();

        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let fs_guard = coord
            .lock_for_strm_dir_cancellable(&strm_dir, None)
            .await
            .unwrap();

        let c = coord.clone();
        let mut handle = tokio::spawn(async move { c.approve_pending_batch("batch_fs_1").await });
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut handle)
                .await
                .is_err(),
            "approve_pending_batch must wait while strm_dir_locks is held"
        );
        assert!(target.exists(), "target file must not be deleted while strm_dir_locks is held");
        assert!(
            coord.lock_for_drive("drv_appr_fs").try_lock().is_ok(),
            "drive_locks must remain free while approve_pending_batch waits on strm_dir_locks"
        );

        drop(fs_guard);
        let stats = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("approve_pending_batch must finish after strm_dir_locks release")
            .unwrap()
            .unwrap();
        assert_eq!(stats.strm_deleted, 1);
        assert!(!target.exists());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_apply_changes_to_task_with_pool_defers_pending_approval_until_cas_commit() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_defer_batch_test_{}",
            Uuid::new_v4().simple()
        ));
        let strm_dir = tmp_dir.join("strm");
        std::fs::create_dir_all(&strm_dir).unwrap();
        std::fs::write(strm_dir.join("A.strm"), "/mount/A.mkv").unwrap();
        std::fs::write(strm_dir.join("B.strm"), "/mount/B.mkv").unwrap();

        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let cfg = AppConfig::default();
        let acc = make_test_sa_account("acc_defer", "proj-defer", true);
        let drive = DriveRecord {
            drive_id: "drv_defer".into(),
            drive_name: "DeferDrive".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            remark: String::new(),
            is_team_drive: false,
            start_page_token: "tok_1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            total_nodes: 2,
        };
        let task = SyncTask {
            id: "task_defer".into(),
            name: "DeferTask".into(),
            enabled: true,
            drive_id: drive.drive_id.clone(),
            cloud_monitor_path: "/DeferDrive/Movies".into(),
            cloud_monitor_folder_id: String::new(),
            local_mount_root: tmp_dir.to_string_lossy().to_string(),
            strm_output_dir: strm_dir.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: true,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 4,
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
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: ".nfo".into(),
            enable_paired_orphan_gc: false,
            protect_subtitles_on_delete: false,
            clean_empty_folders: false,
            direct_folder_delete_fastpath: false,
            circuit_breaker_enabled: true,
            max_delete_count: 1,
            max_delete_ratio: 0.1,
            last_run_at: None,
            last_status: String::new(),
        };
        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let changes = vec![
            ResolvedCloudChange {
                file_id: "f1".into(),
                is_dir: false,
                old_path: Some("/DeferDrive/Movies/A.mkv".into()),
                new_path: None,
                old_parent_id: "dir_m".into(),
                old_name: "A.mkv".into(),
                old_md5: String::new(),
                old_size: 100,
                new_node: None,
                deleted_subtree_files: 0,
            },
            ResolvedCloudChange {
                file_id: "f2".into(),
                is_dir: false,
                old_path: Some("/DeferDrive/Movies/B.mkv".into()),
                new_path: None,
                old_parent_id: "dir_m".into(),
                old_name: "B.mkv".into(),
                old_md5: String::new(),
                old_size: 100,
                new_node: None,
                deleted_subtree_files: 0,
            },
        ];
        let overlay = Arc::new(StagedTreeOverlay::default());
        let mut cached_pool = None;
        let (stats, _, maybe_batch, _) = coord
            .apply_changes_to_task_with_pool(
                &task,
                &acc,
                &drive,
                &changes,
                &overlay,
                &cfg,
                "RealtimeWebhook",
                false,
                &mut cached_pool,
            )
            .await
            .unwrap();
        assert!(stats.circuit_breaker_triggered);
        assert!(maybe_batch.is_some());
        assert!(
            db.list_pending_approvals().await.unwrap().is_empty(),
            "apply_changes_to_task_with_pool must NOT persist PendingApprovalBatch before Step 10 CAS check"
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_incremental_rclone_and_alist_overlap_in_barrier_and_deferred_paths() {
        use axum::{http::StatusCode, routing::post, Router};

        let _tmp_dir = tempfile::tempdir().unwrap();
        let db = Database::open(&_tmp_dir.path().join("test.db")).unwrap();
        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let rclone_hits = Arc::new(AtomicUsize::new(0));
        let alist_hits = Arc::new(AtomicUsize::new(0));
        let both_in_flight = Arc::new(AtomicUsize::new(0));
        let max_combined_in_flight = Arc::new(AtomicUsize::new(0));

        let rc_hits_c = rclone_hits.clone();
        let rc_cur = both_in_flight.clone();
        let rc_max = max_combined_in_flight.clone();
        let rc_app = Router::new().route(
            "/vfs/refresh",
            post(move || {
                let h = rc_hits_c.clone();
                let cur = rc_cur.clone();
                let mx = rc_max.clone();
                async move {
                    let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                    mx.fetch_max(now, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    cur.fetch_sub(1, Ordering::SeqCst);
                    h.fetch_add(1, Ordering::SeqCst);
                    StatusCode::OK
                }
            }),
        );
        let rc_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let rc_addr = rc_listener.local_addr().unwrap();
        let rc_handle = tokio::spawn(async move {
            let _ = axum::serve(rc_listener, rc_app).await;
        });

        let al_hits_c = alist_hits.clone();
        let al_cur = both_in_flight.clone();
        let al_max = max_combined_in_flight.clone();
        let al_app = Router::new().route(
            "/api/fs/list",
            post(move || {
                let h = al_hits_c.clone();
                let cur = al_cur.clone();
                let mx = al_max.clone();
                async move {
                    let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                    mx.fetch_max(now, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    cur.fetch_sub(1, Ordering::SeqCst);
                    h.fetch_add(1, Ordering::SeqCst);
                    StatusCode::OK
                }
            }),
        );
        let al_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let al_addr = al_listener.local_addr().unwrap();
        let al_handle = tokio::spawn(async move {
            let _ = axum::serve(al_listener, al_app).await;
        });

        let mut cfg = AppConfig::default();
        cfg.server.rclone_wait_seconds = 1;
        cfg.rclone_targets.push(RcloneTarget {
            id: "rc1".into(),
            name: "RC-Barrier".into(),
            enabled: true,
            host: format!("http://{}", rc_addr),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 15,
            wait_sync: true,
            regex_mappings: vec![],
            mappings: vec![],
        });
        cfg.alist_targets.push(AlistTarget {
            id: "al1".into(),
            name: "AL-Barrier".into(),
            enabled: true,
            host: format!("http://{}", al_addr),
            token: String::new(),
            timeout_seconds: 15,
            regex_mappings: vec![],
            mappings: vec![],
        });

        let hints = vec![RcloneRefreshHint {
            path: "/Movies/Overlap (2026)/Overlap.mkv".into(),
            is_dir: false,
            is_deleted: false,
        }];
        let alist_paths = vec![("/Movies/Overlap (2026)/Overlap.mkv".to_string(), false)];

        // 1. Barrier path: hold drive_incremental_locks while drive_locks remains free,
        //    and verify Rclone (180ms + 1000ms wait) overlaps with AList (350ms).
        let inc_lock = coord.incremental_lock_for_drive("drv_overlap");
        let inc_guard = inc_lock.lock().await;
        assert!(coord.incremental_lock_for_drive("drv_overlap").try_lock().is_err());
        assert!(coord.lock_for_drive("drv_overlap").try_lock().is_ok());

        let t0 = Instant::now();
        coord
            .dispatch_rclone_and_alist_refresh(&cfg, &hints, &alist_paths, true)
            .await;
        let barrier_elapsed = t0.elapsed();
        drop(inc_guard);

        assert_eq!(rclone_hits.load(Ordering::SeqCst), 1);
        assert_eq!(alist_hits.load(Ordering::SeqCst), 1);
        assert_eq!(
            max_combined_in_flight.load(Ordering::SeqCst),
            2,
            "barrier path must run notify_rclone and notify_alist concurrently"
        );
        assert!(
            barrier_elapsed < Duration::from_millis(1520),
            "barrier path must overlap AList (400ms) with Rclone (200ms) + 1s wait (<1.52s vs serial >=1.6s), took {:?}",
            barrier_elapsed
        );

        // 2. Deferred path: verify Rclone (200ms) and AList (400ms) overlap without rclone_wait_seconds.
        max_combined_in_flight.store(0, Ordering::SeqCst);
        let t1 = Instant::now();
        coord
            .dispatch_rclone_and_alist_refresh(&cfg, &hints, &alist_paths, false)
            .await;
        let deferred_elapsed = t1.elapsed();

        rc_handle.abort();
        al_handle.abort();

        assert_eq!(rclone_hits.load(Ordering::SeqCst), 2);
        assert_eq!(alist_hits.load(Ordering::SeqCst), 2);
        assert_eq!(
            max_combined_in_flight.load(Ordering::SeqCst),
            2,
            "deferred path must run notify_rclone and notify_alist concurrently"
        );
        assert!(
            deferred_elapsed < Duration::from_millis(550),
            "deferred path must overlap Rclone (200ms) and AList (400ms) (<550ms vs serial >=600ms), took {:?}",
            deferred_elapsed
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_strm_dir_locks_normalization_overlap_mapping_roots_and_cancellation() {
        // 1. Lexical path normalization: `.`, `..`, duplicate `/`, and `\\?\` / `//?/` verbatim prefixes.
        let expected_media_strm = if cfg!(windows) {
            "/media/strm"
        } else {
            "/Media/strm"
        };
        assert_eq!(
            SyncCoordinator::normalize_strm_dir_key(Path::new("/Media//a/../strm/./")),
            expected_media_strm
        );
        assert_eq!(
            SyncCoordinator::normalize_strm_dir_key(Path::new("/Media/strm/")),
            expected_media_strm
        );
        assert_eq!(
            SyncCoordinator::normalize_strm_dir_key(Path::new("/")),
            "/"
        );
        assert_eq!(
            SyncCoordinator::normalize_strm_dir_key(Path::new("   ")),
            ""
        );
        assert_eq!(
            SyncCoordinator::normalize_strm_dir_key(Path::new(r"\\?\C:\Media\strm\sub\..")),
            if cfg!(windows) {
                "c:/media/strm"
            } else {
                "C:/Media/strm"
            }
        );
        assert_eq!(
            SyncCoordinator::normalize_strm_dir_key(Path::new("//?/C:/Media//strm/")),
            if cfg!(windows) {
                "c:/media/strm"
            } else {
                "C:/Media/strm"
            }
        );
        assert_eq!(
            SyncCoordinator::normalize_strm_dir_key(Path::new("//?/UNC/server/share//dir/.")),
            "//server/share/dir"
        );

        let tmp_dir = std::env::temp_dir().join(format!(
            "sf_strm_locks_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        // 2. Parent/child overlap serialization + sibling non-overlap concurrency.
        let parent_guard = coord
            .try_lock_strm_dir(Path::new("/Media/strm"))
            .expect("initial lock on /Media/strm must succeed");
        assert!(
            coord.try_lock_strm_dir(Path::new("/Media/strm/sub")).is_none(),
            "child /Media/strm/sub must be blocked while parent /Media/strm is locked"
        );
        assert!(
            coord
                .try_lock_strm_dir(Path::new("/Media//a/../strm/deep/leaf"))
                .is_none(),
            "normalized nested descendant must be blocked while parent is locked"
        );
        let sibling_guard = coord
            .try_lock_strm_dir(Path::new("/Media/strm2"))
            .expect("disjoint sibling /Media/strm2 must NOT be blocked by /Media/strm");
        drop(sibling_guard);
        drop(parent_guard);

        let child_guard = coord
            .try_lock_strm_dir(Path::new("/Media/strm/sub"))
            .expect("lock on child /Media/strm/sub must succeed after parent drop");
        assert!(
            coord.try_lock_strm_dir(Path::new("/Media/strm")).is_none(),
            "parent /Media/strm must be blocked while child /Media/strm/sub is locked"
        );
        drop(child_guard);

        // 3. `collect_task_strm_roots` includes absolute `folder_mappings[*].strm_sub_dir` roots.
        let other_movies = if cfg!(windows) {
            "D:/OtherDisk/movies"
        } else {
            "/OtherDisk/movies"
        };
        let other_movies_4k = if cfg!(windows) {
            "D:/OtherDisk/movies/4k"
        } else {
            "/OtherDisk/movies/4k"
        };
        let other_movies_sub = if cfg!(windows) {
            "D:/OtherDisk/movies/sub"
        } else {
            "/OtherDisk/movies/sub"
        };
        let other_shows = if cfg!(windows) {
            "D:/OtherDisk/shows"
        } else {
            "/OtherDisk/shows"
        };
        let task = SyncTask {
            id: "t_roots".into(),
            name: "RootsTask".into(),
            enabled: true,
            drive_id: "drv_roots".into(),
            cloud_monitor_path: "Drive".into(),
            cloud_monitor_folder_id: String::new(),
            local_mount_root: String::new(),
            strm_output_dir: "/Media/base".into(),
            folder_mappings: vec![
                TaskFolderMapping {
                    cloud_path: "Drive/Anime".into(),
                    cloud_folder_id: String::new(),
                    strm_sub_dir: "anime".into(),
                    local_mount_path: String::new(),
                },
                TaskFolderMapping {
                    cloud_path: "Drive/Movies".into(),
                    cloud_folder_id: String::new(),
                    strm_sub_dir: other_movies.into(),
                    local_mount_path: String::new(),
                },
            ],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: true,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 4,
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
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: ".nfo".into(),
            enable_paired_orphan_gc: false,
            protect_subtitles_on_delete: false,
            clean_empty_folders: false,
            direct_folder_delete_fastpath: false,
            circuit_breaker_enabled: false,
            max_delete_count: 200,
            max_delete_ratio: 0.5,
            last_run_at: None,
            last_status: String::new(),
        };
        let roots = SyncCoordinator::collect_task_strm_roots(&task);
        let multi_guard = coord
            .lock_for_strm_dirs_cancellable(&roots, None)
            .await
            .expect("multi-root lock must succeed");
        assert!(
            coord.try_lock_strm_dir(Path::new("/Media/base/anime")).is_none(),
            "base/anime must be covered by base lock"
        );
        assert!(
            coord
                .try_lock_strm_dir(Path::new(other_movies_4k))
                .is_none(),
            "absolute strm_sub_dir {} and its children must be locked",
            other_movies
        );
        assert!(
            coord.try_lock_strm_dir(Path::new(other_shows)).is_some(),
            "unrelated {} must remain unlocked",
            other_shows
        );

        // 4. `JobControl` cancellation immediately aborts contended `strm_dir_locks` and `drive_locks`.
        let ctrl_fs = Arc::new(JobControl::new());
        let c_fs = coord.clone();
        let ctrl_fs_bg = ctrl_fs.clone();
        let fs_waiter = tokio::spawn(async move {
            c_fs.lock_for_strm_dir_cancellable(Path::new(other_movies_sub), Some(&ctrl_fs_bg))
                .await
        });
        tokio::time::sleep(Duration::from_millis(40)).await;
        ctrl_fs.cancel();
        let fs_res = tokio::time::timeout(Duration::from_millis(300), fs_waiter)
            .await
            .expect("cancelled strm_dir_locks waiter must wake immediately")
            .unwrap();
        assert!(fs_res.is_err(), "cancelled strm_dir_locks wait must return Err");
        drop(multi_guard);

        let drive_lock = coord.lock_for_drive("drv_cancel_lock");
        let _drive_held = drive_lock.lock().await;
        let ctrl_drv = Arc::new(JobControl::new());
        let drive_lock_bg = drive_lock.clone();
        let ctrl_drv_bg = ctrl_drv.clone();
        let drv_waiter = tokio::spawn(async move {
            lock_mutex_owned_cancellable(drive_lock_bg, Some(&ctrl_drv_bg)).await
        });
        tokio::time::sleep(Duration::from_millis(40)).await;
        ctrl_drv.cancel();
        let drv_res = tokio::time::timeout(Duration::from_millis(300), drv_waiter)
            .await
            .expect("cancelled drive_locks waiter must wake immediately")
            .unwrap();
        assert!(drv_res.is_err(), "cancelled drive_locks wait must return Err");

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_incremental_apply_snapshot_isolates_from_concurrent_replace_drive_tree() {
        let tmp_dir = std::env::temp_dir().join(format!("sf_inc_snap_{}", Uuid::new_v4().simple()));
        let strm_dir = tmp_dir.join("strm");
        std::fs::create_dir_all(strm_dir.join("Anime")).unwrap();
        let dup_strm = strm_dir.join("Anime").join("E01.strm");
        std::fs::write(&dup_strm, "/mnt/Drive/Anime/E01.mkv").unwrap();

        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let acc = make_test_sa_account_with_token_uri("sa_snap", String::new());
        db.upsert_account(&acc).await.unwrap();
        let drive = DriveRecord {
            drive_id: "drv_snap".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Drive".into(),
            remark: String::new(),
            is_team_drive: false,
            start_page_token: "tok_10".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 6,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        db.upsert_drive(&drive).await.unwrap();
        let nodes = vec![
            CloudNode {
                id: "drv_snap".into(),
                drive_id: "drv_snap".into(),
                parent_id: String::new(),
                name: "Drive".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 0,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            },
            CloudNode {
                id: "dir_anime".into(),
                drive_id: "drv_snap".into(),
                parent_id: "drv_snap".into(),
                name: "Anime".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 0,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            },
            CloudNode {
                id: "dup_a".into(),
                drive_id: "drv_snap".into(),
                parent_id: "dir_anime".into(),
                name: "E01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 500 * 1024 * 1024,
                md5_checksum: "md5a".into(),
                modified_time: 0,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            },
            CloudNode {
                id: "dup_b".into(),
                drive_id: "drv_snap".into(),
                parent_id: "dir_anime".into(),
                name: "E01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 500 * 1024 * 1024,
                md5_checksum: "md5b".into(),
                modified_time: 0,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            },
            CloudNode {
                id: "dir_moved".into(),
                drive_id: "drv_snap".into(),
                parent_id: "dir_anime".into(),
                name: "Season2".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 0,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            },
            CloudNode {
                id: "moved_ep".into(),
                drive_id: "drv_snap".into(),
                parent_id: "dir_moved".into(),
                name: "E02.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 500 * 1024 * 1024,
                md5_checksum: "md5e2".into(),
                modified_time: 0,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            },
        ];
        db.replace_drive_tree(&drive, &nodes).await.unwrap();

        let task = SyncTask {
            id: "t_snap".into(),
            name: "SnapTask".into(),
            enabled: true,
            drive_id: "drv_snap".into(),
            cloud_monitor_path: "Drive".into(),
            cloud_monitor_folder_id: String::new(),
            local_mount_root: "/mnt/Drive".into(),
            strm_output_dir: strm_dir.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: true,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 4,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Local,
            cloud_link_type: CloudLinkType::Cd2,
            cloud_base_url: String::new(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 1,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: false,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: ".nfo".into(),
            enable_paired_orphan_gc: false,
            protect_subtitles_on_delete: false,
            clean_empty_folders: false,
            direct_folder_delete_fastpath: false,
            circuit_breaker_enabled: false,
            max_delete_count: 200,
            max_delete_ratio: 0.5,
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_task(&task).await.unwrap();

        let mut overlay = StagedTreeOverlay::default();
        overlay.mark_deleted_file("dup_a".into());
        let changes = vec![
            ResolvedCloudChange {
                file_id: "dup_a".into(),
                is_dir: false,
                old_path: Some("/Drive/Anime/E01.mkv".into()),
                new_path: None,
                old_parent_id: "dir_anime".into(),
                old_name: "E01.mkv".into(),
                old_md5: "md5a".into(),
                old_size: 500 * 1024 * 1024,
                new_node: None,
                deleted_subtree_files: 0,
            },
            ResolvedCloudChange {
                file_id: "dir_moved".into(),
                is_dir: true,
                old_path: None,
                new_path: Some("/Drive/Anime/Season2".into()),
                old_parent_id: String::new(),
                old_name: String::new(),
                old_md5: String::new(),
                old_size: 0,
                new_node: Some(nodes[4].clone()),
                deleted_subtree_files: 0,
            },
        ];

        // Pre-snapshot under `drive_locks`, then clobber `gd_nodes` (simulating a concurrent
        // `pull_drive_full_tree_two_phase` after `drive_locks` is released).
        let changes_for_snap = changes.clone();
        let apply_snapshot = db
            .run_blocking(move |bdb| {
                Ok(SyncCoordinator::build_incremental_apply_snapshot(
                    &bdb,
                    "drv_snap",
                    &changes_for_snap,
                    &overlay,
                ))
            })
            .await
            .unwrap();
        db.replace_drive_tree(&drive, &[]).await.unwrap();
        assert_eq!(db.list_all_drive_nodes("drv_snap").await.unwrap().len(), 1);

        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        let mut cached_read_pool = None;
        let (stats, _, _, _) = coord
            .apply_changes_to_task_with_pool_snapshot(
                &task,
                &acc,
                &drive,
                &changes,
                &apply_snapshot,
                &AppConfig::default(),
                "RealtimeWebhook",
                false,
                &mut cached_read_pool,
            )
            .await
            .unwrap();

        assert_eq!(
            stats.duplicate_siblings_spared, 1,
            "surviving sibling protection must come from pre-snapshot, not clobbered gd_nodes"
        );
        assert!(
            dup_strm.exists(),
            "E01.strm must be spared because dup_b was snapshotted before gd_nodes replacement"
        );
        assert_eq!(
            stats.strm_created, 1,
            "moved directory descendant STRM must come from pre-snapshot, not clobbered gd_nodes"
        );
        assert!(strm_dir.join("Anime").join("Season2").join("E02.strm").exists());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_pull_drive_full_tree_two_phase_concurrent_sync_applies_window_atomically_or_aborts() {
        use axum::{routing::get, routing::post, Json, Router};

        async fn run_scenario(fail_phase_1b: bool) {
            let tmp_dir = std::env::temp_dir().join(format!(
                "sf_conc_pull_{}_{}",
                fail_phase_1b,
                Uuid::new_v4().simple()
            ));
            std::fs::create_dir_all(&tmp_dir).unwrap();
            let db = Database::open(&tmp_dir.join("test.db")).unwrap();
            let drive_id = if fail_phase_1b {
                "drv_conc_err"
            } else {
                "drv_conc_ok"
            };
            let acc = make_test_sa_account_with_token_uri("sa_conc_pull", String::new());
            db.upsert_account(&acc).await.unwrap();
            let initial_drive = DriveRecord {
                drive_id: drive_id.into(),
                account_id: acc.id.clone(),
                watch_account_id: String::new(),
                pool_id: String::new(),
                pull_concurrency_mode: "manual".into(),
                pull_concurrency: 1,
                pull_stream_cap: 1,
                pull_calibrated_at: None,
                drive_name: "ConcDrive".into(),
                remark: String::new(),
                is_team_drive: false,
                start_page_token: "tok_100".into(),
                watch_channel_id: String::new(),
                watch_resource_id: String::new(),
                watch_expiration: None,
                total_nodes: 2,
                last_full_sync_at: None,
                last_inc_sync_at: None,
            };
            db.upsert_drive(&initial_drive).await.unwrap();
            db.replace_drive_tree(
                &initial_drive,
                &[
                    CloudNode {
                        id: drive_id.into(),
                        drive_id: drive_id.into(),
                        parent_id: String::new(),
                        name: "ConcDrive".into(),
                        mime_type: "application/vnd.google-apps.folder".into(),
                        is_dir: true,
                        size: 0,
                        md5_checksum: String::new(),
                        modified_time: 0,
                        trashed: false,
                        shortcut_target_id: String::new(),
                        shortcut_target_mime: String::new(),
                    },
                    CloudNode {
                        id: "existing_file".into(),
                        drive_id: drive_id.into(),
                        parent_id: drive_id.into(),
                        name: "Old.mkv".into(),
                        mime_type: "video/x-matroska".into(),
                        is_dir: false,
                        size: 2048,
                        md5_checksum: "md5old".into(),
                        modified_time: 0,
                        trashed: false,
                        shortcut_target_id: String::new(),
                        shortcut_target_mime: String::new(),
                    },
                ],
            )
            .await
            .unwrap();

            let db_for_files = db.clone();
            let drive_id_owned = drive_id.to_string();
            let drive_id_changes = drive_id.to_string();
            let app = Router::new()
                .route(
                    "/token",
                    post(|| async {
                        Json(serde_json::json!({
                            "access_token": "mock_access_token",
                            "expires_in": 3600,
                            "token_type": "Bearer"
                        }))
                    }),
                )
                .route(
                    "/changes/startPageToken",
                    get(|| async { Json(serde_json::json!({ "startPageToken": "tok_100" })) }),
                )
                .route(
                    "/files",
                    get(move || {
                        let db_c = db_for_files.clone();
                        let did = drive_id_owned.clone();
                        async move {
                            // Simulate a concurrent incremental sync advancing `start_page_token`
                            // from `tok_100` -> `tok_150` and inserting `concurrent_file` during Phase 1a!
                            db_c.upsert_node(&CloudNode {
                                id: "concurrent_file".into(),
                                drive_id: did.clone(),
                                parent_id: did.clone(),
                                name: "Concurrent.mkv".into(),
                                mime_type: "video/x-matroska".into(),
                                is_dir: false,
                                size: 4096,
                                md5_checksum: "md5conc".into(),
                                modified_time: 0,
                                trashed: false,
                                shortcut_target_id: String::new(),
                                shortcut_target_mime: String::new(),
                            })
                            .await
                            .unwrap();
                            db_c.refresh_drive_stats_and_token(&did, "tok_150")
                                .await
                                .unwrap();
                            // Full-tree listing reflects snapshot @ tok_100 (lacks `concurrent_file`).
                            Json(serde_json::json!({
                                "files": [{
                                    "id": "listed_file",
                                    "name": "Listed.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": [did],
                                    "size": "1024",
                                    "md5Checksum": "md5listed",
                                    "modifiedTime": "2026-01-01T00:00:00Z",
                                    "trashed": false
                                }]
                            }))
                        }
                    }),
                )
                .route(
                    "/changes",
                    get(move || {
                        let did = drive_id_changes.clone();
                        async move {
                            if fail_phase_1b {
                                return (
                                    axum::http::StatusCode::BAD_REQUEST,
                                    Json(serde_json::json!({ "error": "simulated phase 1b failure" })),
                                );
                            }
                            (
                                axum::http::StatusCode::OK,
                                Json(serde_json::json!({
                                    "newStartPageToken": "tok_160",
                                    "changes": [{
                                        "fileId": "concurrent_file",
                                        "removed": false,
                                        "file": {
                                            "id": "concurrent_file",
                                            "name": "Concurrent.mkv",
                                            "mimeType": "video/x-matroska",
                                            "parents": [did],
                                            "size": "4096",
                                            "md5Checksum": "md5conc",
                                            "modifiedTime": "2026-01-01T00:01:00Z",
                                            "trashed": false
                                        }
                                    }]
                                })),
                            )
                        }
                    }),
                );

            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let base_url = format!("http://{}", addr);
            let srv = tokio::spawn(async move {
                let _ = axum::serve(listener, app).await;
            });

            let coord = SyncCoordinator::new(
                db.clone(),
                GoogleDriveHub::new("", 50.0).unwrap(),
                IntegrationDispatcher::new().unwrap(),
            );
            coord
                .gdrive
                .set_test_token_uri_override(format!("{}/token", base_url));
            coord.gdrive.set_test_drive_api_base(base_url);

            let res = coord
                .pull_drive_full_tree_two_phase(
                    drive_id,
                    None,
                    false,
                    true, // defer_window_token = true
                    false,
                )
                .await;
            srv.abort();

            if fail_phase_1b {
                assert!(
                    res.is_err(),
                    "pull must abort when concurrent sync advanced token and Phase 1b failed"
                );
                let drv = db.get_drive(drive_id).await.unwrap().unwrap();
                assert_eq!(
                    drv.start_page_token, "tok_150",
                    "cursor must remain at concurrent sync token tok_150"
                );
                assert!(
                    db.get_node("concurrent_file").await.unwrap().is_some(),
                    "concurrent_file must NOT be clobbered when Phase 1b fails"
                );
                assert!(
                    db.get_node("existing_file").await.unwrap().is_some(),
                    "existing gd_nodes must remain untouched on abort"
                );
            } else {
                let outcome = res
                    .expect("pull must succeed when Phase 1b covers [tok_100 -> tok_160]")
                    .expect("pull must return Some(outcome)");
                assert!(outcome.needs_reconcile);
                assert!(outcome.has_unresolved_delete);
                assert!(
                    outcome.deferred_window_changes.is_empty(),
                    "window changes must be atomically applied under drive_locks (not deferred) when concurrent sync ran"
                );
                assert!(outcome.pending_window_token.is_none());
                let drv = db.get_drive(drive_id).await.unwrap().unwrap();
                assert_eq!(drv.start_page_token, "tok_160");
                assert!(
                    db.get_node("concurrent_file").await.unwrap().is_some(),
                    "concurrent_file must be present in gd_nodes immediately after Phase 2"
                );
                assert!(
                    db.get_node("listed_file").await.unwrap().is_some(),
                    "listed_file from Phase 1a must be present in gd_nodes"
                );
            }
            let _ = std::fs::remove_dir_all(&tmp_dir);
        }

        run_scenario(false).await;
        run_scenario(true).await;
    }

    #[test]
    fn test_staged_overlay_secondary_index_surviving_sibling_parity() {
        let tmp_dir = std::env::temp_dir().join(format!("strmflow_ov_idx_{}", Uuid::new_v4()));
        let _ = std::fs::create_dir_all(&tmp_dir);
        let db = Database::open(&tmp_dir.join("ov_idx.db")).unwrap();

        let drive = DriveRecord {
            drive_id: "drv1".into(),
            account_id: "a1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "gd".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        let bdb = db.blocking();
        bdb.upsert_drive(&drive).unwrap();
        let make_node = |id: &str, parent_id: &str, name: &str, is_dir: bool, trashed: bool| CloudNode {
            id: id.into(),
            drive_id: "drv1".into(),
            parent_id: parent_id.into(),
            name: name.into(),
            mime_type: if is_dir {
                "application/vnd.google-apps.folder".into()
            } else {
                "video/x-matroska".into()
            },
            is_dir,
            size: 100,
            md5_checksum: String::new(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed,
        };
        bdb.replace_drive_tree(
            &drive,
            &[
                make_node("dir_a", "drv1", "DirA", true, false),
                make_node("dir_b", "drv1", "DirB", true, false),
                make_node("db_orig", "dir_a", "E01.mkv", false, false),
            ],
        )
        .unwrap();

        let mut overlay = StagedTreeOverlay::default();
        // 1. Upsert a new sibling in dir_a with same name E01.mkv
        overlay.upsert(make_node("ov_sib", "dir_a", "E01.mkv", false, false));
        assert!(overlay
            .find_surviving_sibling(&bdb, "drv1", "dir_a", "E01.mkv", "db_orig")
            .unwrap());
        // Different drive/parent/name must not match
        assert!(!overlay
            .find_surviving_sibling(&bdb, "drv_other", "dir_a", "E01.mkv", "db_orig")
            .unwrap());
        assert!(!overlay
            .find_surviving_sibling(&bdb, "drv1", "dir_b", "E01.mkv", "db_orig")
            .unwrap());

        // 2. Rename ov_sib -> E02.mkv: old (dir_a, E01.mkv) must no longer match via overlay
        overlay.upsert(make_node("ov_sib", "dir_a", "E02.mkv", false, false));
        assert!(!overlay
            .find_surviving_sibling(&bdb, "drv1", "dir_a", "E01.mkv", "db_orig")
            .unwrap());
        assert!(overlay
            .find_surviving_sibling(&bdb, "drv1", "dir_a", "E02.mkv", "other")
            .unwrap());

        // 3. Move ov_sib to dir_b: old (dir_a, E02.mkv) removed, new (dir_b, E02.mkv) present
        overlay.upsert(make_node("ov_sib", "dir_b", "E02.mkv", false, false));
        assert!(!overlay
            .find_surviving_sibling(&bdb, "drv1", "dir_a", "E02.mkv", "other")
            .unwrap());
        assert!(overlay
            .find_surviving_sibling(&bdb, "drv1", "dir_b", "E02.mkv", "other")
            .unwrap());

        // 4. Mark ov_sib as trashed via upsert: must no longer count as surviving sibling
        overlay.upsert(make_node("ov_sib", "dir_b", "E02.mkv", false, true));
        assert!(!overlay
            .find_surviving_sibling(&bdb, "drv1", "dir_b", "E02.mkv", "other")
            .unwrap());

        // 5. Upsert alive again, then mark_deleted_file
        overlay.upsert(make_node("ov_sib", "dir_b", "E02.mkv", false, false));
        assert!(overlay
            .find_surviving_sibling(&bdb, "drv1", "dir_b", "E02.mkv", "other")
            .unwrap());
        overlay.mark_deleted_file("ov_sib".into());
        assert!(!overlay
            .find_surviving_sibling(&bdb, "drv1", "dir_b", "E02.mkv", "other")
            .unwrap());

        // 6. Directory upsert + mark_deleted_dir
        overlay.upsert(make_node("sub_dir", "dir_a", "Season 1", true, false));
        assert!(overlay
            .find_surviving_sibling(&bdb, "drv1", "dir_a", "Season 1", "other_dir")
            .unwrap());
        overlay.mark_deleted_dir("sub_dir".into());
        assert!(!overlay
            .find_surviving_sibling(&bdb, "drv1", "dir_a", "Season 1", "other_dir")
            .unwrap());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_staged_overlay_path_memoization_backfill_and_delete_invalidation() {
        let tmp_dir = std::env::temp_dir().join(format!("strmflow_ov_memo_{}", Uuid::new_v4()));
        let _ = std::fs::create_dir_all(&tmp_dir);
        let db = Database::open(&tmp_dir.join("ov_memo.db")).unwrap();

        let drive = DriveRecord {
            drive_id: "drv1".into(),
            account_id: "a1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "gd".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        let bdb = db.blocking();
        bdb.upsert_drive(&drive).unwrap();
        let make_node = |id: &str, parent_id: &str, name: &str, is_dir: bool| CloudNode {
            id: id.into(),
            drive_id: "drv1".into(),
            parent_id: parent_id.into(),
            name: name.into(),
            mime_type: if is_dir {
                "application/vnd.google-apps.folder".into()
            } else {
                "video/x-matroska".into()
            },
            is_dir,
            size: 100,
            md5_checksum: String::new(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        bdb.replace_drive_tree(&drive, &[make_node("dir_a", "drv1", "DirA", true)])
            .unwrap();

        let mut overlay = StagedTreeOverlay::default();
        overlay.upsert(make_node("file_1", "dir_a", "file1.mkv", false));
        overlay.upsert(make_node("file_orphan", "dir_missing", "orphan.mkv", false));

        let ids = vec![
            Some("file_1".to_string()),
            Some("file_orphan".to_string()),
            None,
        ];
        let initial = overlay.resolve_node_paths_batch_cached(&bdb, &ids).unwrap();
        assert_eq!(
            initial,
            vec![Some("/gd/DirA/file1.mkv".to_string()), None, None]
        );
        assert_eq!(
            overlay.resolved_paths.get("file_1"),
            Some(&Some("/gd/DirA/file1.mkv".to_string()))
        );
        assert_eq!(overlay.resolved_paths.get("file_orphan"), Some(&None));

        // Backfill missing ancestor: preserves Some entries while clearing None orphan entries
        overlay.upsert_backfilled_ancestor(make_node("dir_missing", "drv1", "MissingDir", true));
        assert_eq!(
            overlay.resolved_paths.get("file_1"),
            Some(&Some("/gd/DirA/file1.mkv".to_string())),
            "already-resolved Some paths must stay cached across backfill"
        );
        assert!(
            !overlay.resolved_paths.contains_key("file_orphan"),
            "previously unresolved None orphan entries must be invalidated on backfill"
        );

        let after_backfill = overlay.resolve_node_paths_batch_cached(&bdb, &ids).unwrap();
        assert_eq!(
            after_backfill,
            vec![
                Some("/gd/DirA/file1.mkv".to_string()),
                Some("/gd/MissingDir/orphan.mkv".to_string()),
                None
            ]
        );

        // Deleting dir_a invalidates file_1 while preserving file_orphan
        overlay.mark_deleted_dir("dir_a".into());
        let after_delete = overlay.resolve_node_paths_batch_cached(&bdb, &ids).unwrap();
        assert_eq!(
            after_delete,
            vec![None, Some("/gd/MissingDir/orphan.mkv".to_string()), None]
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
