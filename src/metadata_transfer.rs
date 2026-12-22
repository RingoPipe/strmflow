use crate::db::Database;
use crate::gdrive::{
    GoogleDriveHub, MetadataUploadSpec, PoolCallCtx, PoolErrorKind, ResumableUploadSpec,
};
use crate::job_control::JobControl;
use crate::models::{CloudNode, DownstreamChangeEvent, GoogleAccount, PoolScheduleStrategy};
use crate::path_confinement::join_rel_path;
use anyhow::{anyhow, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;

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

#[cfg(test)]
use crate::path_utils::ATOMIC_COPY_CHUNK_BYTES as COPY_CHUNK_BYTES;
pub use crate::path_utils::{atomic_copy_file, atomic_write_file, replace_file_atomically};

pub(crate) struct CancelOnDrop {
    ctrl: Option<Arc<JobControl>>,
}

impl CancelOnDrop {
    pub(crate) fn new(ctrl: Arc<JobControl>) -> Self {
        Self { ctrl: Some(ctrl) }
    }

    pub(crate) fn disarm(&mut self) {
        self.ctrl = None;
    }
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if let Some(ctrl) = self.ctrl.take() {
            ctrl.cancel();
        }
    }
}

#[derive(Clone)]
pub struct MetaReadPool {
    pub accounts: Arc<Vec<GoogleAccount>>,
    pub pool_key: String,
    pub strategy: PoolScheduleStrategy,
    pub cooldown_base_secs: u64,
}

#[derive(Clone)]
pub struct MetaWritePool {
    pub accounts: Arc<Vec<GoogleAccount>>,
    pub pool_key: String,
    pub strategy: PoolScheduleStrategy,
    pub cooldown_base_secs: u64,
}

#[derive(Clone)]
pub struct MetaDownloadItem {
    pub node: CloudNode,
    pub full_cp: String,
    pub rel_path: String,
    pub dst: PathBuf,
    pub dst_display: String,
    pub local_mount_root: String,
    pub use_local_mount: bool,
    pub is_overwrite: bool,
}

pub type LocalMountResolver = Arc<dyn Fn(&Path) -> Result<PathBuf> + Send + Sync>;
pub type RateLimitBackoffCb = Arc<dyn Fn(usize, usize) + Send + Sync>;
pub type DownloadProgressCb = Arc<dyn Fn(usize, usize, usize) + Send + Sync>;

pub struct MetaDownloadOptions {
    pub drive_id: String,
    pub concurrency: usize,
    pub control: Option<Arc<JobControl>>,
    pub stream_to_path: bool,
    pub local_mount_resolver: Option<LocalMountResolver>,
    pub on_rate_limit_backoff: Option<RateLimitBackoffCb>,
    pub on_progress: Option<DownloadProgressCb>,
}

pub struct MetaDownloadOutcome {
    pub was_cancelled: bool,
    pub downloaded: usize,
    pub events: Vec<Option<DownstreamChangeEvent>>,
    pub succeeded_items: Vec<(usize, MetaDownloadItem)>,
    pub errors: Vec<(String, String)>,
}

/// Maximum size of a single local metadata file pre-read into memory while `strm_dir_locks` is held.
/// Larger files (e.g., Blu-ray PGS `.sup` tracks) fall back to on-demand disk reads during upload.
pub const UPLOAD_PRELOAD_MAX_FILE_BYTES: usize = 2 * 1024 * 1024;

/// Maximum cumulative bytes pre-read into memory across a single upload batch to avoid OOM spikes.
pub const UPLOAD_PRELOAD_MAX_BATCH_BYTES: usize = 32 * 1024 * 1024;

/// Tracks per-file and cumulative batch byte limits when snapshotting local upload payloads under
/// `strm_dir_locks`. Files exceeding either limit return `None` so uploads fall back to disk reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadPreloadBudget {
    max_file_bytes: usize,
    remaining_batch_bytes: usize,
}

impl UploadPreloadBudget {
    pub fn new(max_file_bytes: usize, max_batch_bytes: usize) -> Self {
        Self {
            max_file_bytes,
            remaining_batch_bytes: max_batch_bytes,
        }
    }

    pub fn default_caps() -> Self {
        Self::new(
            UPLOAD_PRELOAD_MAX_FILE_BYTES,
            UPLOAD_PRELOAD_MAX_BATCH_BYTES,
        )
    }

    pub fn remaining_bytes(&self) -> usize {
        self.remaining_batch_bytes
    }

    pub fn try_preload_file(&mut self, path: &Path) -> Option<Vec<u8>> {
        let cap = self.max_file_bytes.min(self.remaining_batch_bytes);
        if cap == 0 {
            return None;
        }
        let io_path = crate::path_utils::to_windows_io_path(path);
        let meta = std::fs::metadata(io_path.as_ref()).ok()?;
        if !meta.is_file() {
            return None;
        }
        let file_len = usize::try_from(meta.len()).ok()?;
        if file_len > cap {
            return None;
        }
        let file = std::fs::File::open(io_path.as_ref()).ok()?;
        let mut buf = Vec::with_capacity(file_len);
        let mut limited = std::io::Read::take(file, (cap as u64).saturating_add(1));
        std::io::Read::read_to_end(&mut limited, &mut buf).ok()?;
        if buf.len() > cap {
            return None;
        }
        self.remaining_batch_bytes = self.remaining_batch_bytes.saturating_sub(buf.len());
        Some(buf)
    }
}

#[derive(Clone)]
pub struct MetaUploadItem {
    pub drive_id: String,
    pub parent_id: String,
    pub existing_file_id: Option<String>,
    pub file_name: String,
    pub rel_path: String,
    pub src: PathBuf,
    pub preloaded_bytes: Option<Vec<u8>>,
}

pub struct MetaUploadOptions {
    pub concurrency: usize,
    pub use_resumable: bool,
    pub upsert_node_immediately: bool,
    pub control: Option<Arc<JobControl>>,
}

pub struct MetaUploadOutcome {
    pub was_cancelled: bool,
    pub uploaded_items: Vec<(String, CloudNode)>,
    pub errors: Vec<(String, String)>,
}

/// Shared concurrent metadata download and upload pipeline used by both the sync engine
/// and the File Manager. Provides SA-pooled failover, local-mount fallback copying,
/// dynamic 429 concurrency backoff, cooperative `JobControl` pause/cancel, progress
/// callbacks, and SQLite self-upload recording.
#[derive(Clone)]
pub struct MetadataTransferPipeline {
    gdrive: GoogleDriveHub,
    db: Database,
}

impl MetadataTransferPipeline {
    pub fn new(gdrive: GoogleDriveHub, db: Database) -> Self {
        Self { gdrive, db }
    }

    pub async fn download_batch(
        &self,
        items: Vec<MetaDownloadItem>,
        read_pool: &MetaReadPool,
        opts: MetaDownloadOptions,
    ) -> MetaDownloadOutcome {
        let orig_len = items.len();
        let mut events: Vec<Option<DownstreamChangeEvent>> = vec![None; orig_len];
        let mut seen_dsts: HashSet<PathBuf> = HashSet::with_capacity(orig_len);
        let unique_dls: Vec<(usize, MetaDownloadItem)> = items
            .into_iter()
            .enumerate()
            .filter(|(_, item)| seen_dsts.insert(item.dst.clone()))
            .collect();
        let dl_total = unique_dls.len();
        let mut errors: Vec<(String, String)> = Vec::new();
        let mut succeeded_items: Vec<(usize, MetaDownloadItem)> = Vec::new();
        let mut downloaded = 0usize;
        let mut was_cancelled = false;

        if dl_total == 0 {
            return MetaDownloadOutcome {
                was_cancelled,
                downloaded,
                events,
                succeeded_items,
                errors,
            };
        }

        let limiter = AdaptiveSlotLimiter::new(opts.concurrency.max(1).min(dl_total));
        let default_ctrl = opts.control.is_none().then(JobControl::new);
        let effective_ctrl: &JobControl = opts
            .control
            .as_deref()
            .unwrap_or_else(|| default_ctrl.as_ref().unwrap());
        let batch_ctrl = Arc::new(JobControl::new());
        if let Some(ref parent) = opts.control {
            parent.link_child(&batch_ctrl);
        }
        let done_cnt = Arc::new(AtomicUsize::new(0));
        let read_accts = read_pool.accounts.clone();
        let read_strat = read_pool.strategy;
        let read_cd = read_pool.cooldown_base_secs;
        let mut join_set = tokio::task::JoinSet::new();
        // Declare cancel_guard after join_set so dropping download_batch cancels
        // batch_ctrl (stopping blocking chunked copies) before aborting JoinSet tasks.
        let mut cancel_guard = CancelOnDrop::new(Arc::clone(&batch_ctrl));

        for (idx, item) in unique_dls {
            let Some(slot_guard) = limiter.acquire(effective_ctrl).await else {
                was_cancelled = true;
                break;
            };
            let hub = self.gdrive.clone();
            let accts = read_accts.clone();
            let pkey = read_pool.pool_key.clone();
            let did = opts.drive_id.clone();
            let dc = done_cnt.clone();
            let ctrl = Arc::clone(&batch_ctrl);
            let lim = limiter.clone();
            let stream_to_path = opts.stream_to_path;
            let local_mount_resolver = opts.local_mount_resolver.clone();
            let on_rl = opts.on_rate_limit_backoff.clone();
            let on_prog = opts.on_progress.clone();

            join_set.spawn(async move {
                let _slot_guard = slot_guard;
                if ctrl.is_cancelled() {
                    return None;
                }
                let res: Result<()> = async {
                    if item.use_local_mount {
                        let local_mount_root = item.local_mount_root.clone();
                        let rel_path = item.rel_path.clone();
                        let dst = item.dst.clone();
                        let ctrl_bg = Arc::clone(&ctrl);
                        tokio::task::spawn_blocking(move || -> Result<()> {
                            let raw_src = join_rel_path(Path::new(&local_mount_root), &rel_path)?;
                            let src = match local_mount_resolver {
                                Some(ref resolver) => resolver(&raw_src)?,
                                None => raw_src,
                            };
                            atomic_copy_file(&src, &dst, Some(ctrl_bg.as_ref()))
                        })
                        .await
                        .map_err(|e| anyhow!("元数据本地复制任务异常: {}", e))??;
                    } else if stream_to_path {
                        let pool_ctx = PoolCallCtx {
                            candidates: &accts,
                            pool_key: &pkey,
                            strategy: read_strat,
                            cooldown_base_secs: read_cd,
                        };
                        hub.pool()
                            .download_file_to_path_pooled_controlled(
                                pool_ctx,
                                &did,
                                &item.node.id,
                                &item.dst,
                                Some(ctrl.as_ref()),
                            )
                            .await?;
                    } else {
                        let pool_ctx = PoolCallCtx {
                            candidates: &accts,
                            pool_key: &pkey,
                            strategy: read_strat,
                            cooldown_base_secs: read_cd,
                        };
                        let bytes = hub
                            .pool()
                            .download_file_bytes_pooled_controlled(
                                pool_ctx,
                                &did,
                                &item.node.id,
                                Some(ctrl.as_ref()),
                            )
                            .await?;
                        if ctrl.is_cancelled() {
                            return Err(anyhow!("任务已取消"));
                        }
                        let dst = item.dst.clone();
                        tokio::task::spawn_blocking(move || -> Result<()> {
                            atomic_write_file(&dst, &bytes)
                        })
                        .await
                        .map_err(|e| anyhow!("元数据本地写入任务异常: {}", e))??;
                    }
                    Ok(())
                }
                .await;

                if ctrl.is_cancelled() && res.is_err() {
                    return None;
                }

                match &res {
                    Ok(()) => {
                        lim.record_success();
                    }
                    Err(e) => {
                        if !item.use_local_mount
                            && crate::gdrive::classify_error(&e.to_string())
                                == PoolErrorKind::RateLimited
                        {
                            if let Some((prev, next)) = lim.record_rate_limit() {
                                if let Some(ref cb) = on_rl {
                                    cb(prev, next);
                                }
                            }
                        }
                    }
                }

                let done = dc.fetch_add(1, Ordering::Relaxed) + 1;
                if let Some(ref cb) = on_prog {
                    cb(done, dl_total, lim.current_cap());
                }
                Some((idx, item, res))
            });
        }

        while let Some(join_res) = join_set.join_next().await {
            match join_res {
                Ok(Some((idx, item, res))) => match res {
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
                            cloud_rel_path: item.full_cp.clone(),
                            local_path: item.dst.to_string_lossy().to_string(),
                            file_size: item.node.size,
                        });
                        succeeded_items.push((idx, item));
                    }
                    Err(e) => errors.push((item.rel_path, e.to_string())),
                },
                Ok(None) => {}
                Err(join_err) => {
                    crate::metrics::record_join_error("metadata_download", join_err, None);
                }
            }
        }
        cancel_guard.disarm();
        succeeded_items.sort_by_key(|(idx, _)| *idx);

        if effective_ctrl.is_cancelled() {
            was_cancelled = true;
        }

        MetaDownloadOutcome {
            was_cancelled,
            downloaded,
            events,
            succeeded_items,
            errors,
        }
    }

    pub async fn upload_batch(
        &self,
        items: Vec<MetaUploadItem>,
        write_pool: &MetaWritePool,
        opts: MetaUploadOptions,
    ) -> MetaUploadOutcome {
        let mut uploaded_items = Vec::new();
        let mut errors = Vec::new();
        let mut was_cancelled = false;

        if items.is_empty() {
            return MetaUploadOutcome {
                was_cancelled,
                uploaded_items,
                errors,
            };
        }

        let eff_conc = opts.concurrency.max(1).min(items.len());
        let sem = Arc::new(Semaphore::new(eff_conc));
        let default_ctrl = opts.control.is_none().then(JobControl::new);
        let effective_ctrl: &JobControl = opts
            .control
            .as_deref()
            .unwrap_or_else(|| default_ctrl.as_ref().unwrap());
        let batch_ctrl = Arc::new(JobControl::new());
        if let Some(ref parent) = opts.control {
            parent.link_child(&batch_ctrl);
        }
        let w_accts = write_pool.accounts.clone();
        let w_strat = write_pool.strategy;
        let w_cd = write_pool.cooldown_base_secs;
        let mut join_set = tokio::task::JoinSet::new();
        // Declare cancel_guard after join_set so dropping upload_batch cancels
        // batch_ctrl before JoinSet aborts spawned tasks.
        let mut cancel_guard = CancelOnDrop::new(Arc::clone(&batch_ctrl));

        for item in items {
            if effective_ctrl.wait_if_paused_or_cancelled().await {
                was_cancelled = true;
                break;
            }
            let permit = tokio::select! {
                biased;
                _ = effective_ctrl.cancelled() => {
                    was_cancelled = true;
                    break;
                }
                res = sem.clone().acquire_owned() => match res {
                    Ok(permit) => permit,
                    Err(_) => break,
                },
            };
            if effective_ctrl.wait_if_paused_or_cancelled().await {
                was_cancelled = true;
                drop(permit);
                break;
            }
            let hub = self.gdrive.clone();
            let accts = w_accts.clone();
            let pkey = write_pool.pool_key.clone();
            let use_resumable = opts.use_resumable;
            let ctrl = Arc::clone(&batch_ctrl);
            join_set.spawn(async move {
                let _permit = permit;
                if ctrl.is_cancelled() {
                    return None;
                }
                let pool_ctx = PoolCallCtx {
                    candidates: &accts,
                    pool_key: &pkey,
                    strategy: w_strat,
                    cooldown_base_secs: w_cd,
                };
                let upload_res = if use_resumable {
                    hub.pool()
                        .upload_file_resumable_pooled_controlled(
                            pool_ctx,
                            ResumableUploadSpec {
                                drive_id: &item.drive_id,
                                parent_id: &item.parent_id,
                                existing_file_id: item.existing_file_id.as_deref(),
                                file_name: &item.file_name,
                                source_path: &item.src,
                                control: Some(ctrl.as_ref()),
                            },
                        )
                        .await
                } else {
                    let bytes = match item.preloaded_bytes {
                        Some(b) => b,
                        None => {
                            let src_path = item.src.clone();
                            match tokio::task::spawn_blocking(move || {
                                std::fs::read(crate::path_utils::to_windows_io_path(&src_path))
                            })
                            .await
                            {
                                Ok(Ok(b)) => b,
                                Ok(Err(e)) => {
                                    if ctrl.is_cancelled() {
                                        return None;
                                    }
                                    return Some((item.rel_path, Err(e.to_string())));
                                }
                                Err(e) => {
                                    if ctrl.is_cancelled() {
                                        return None;
                                    }
                                    return Some((
                                        item.rel_path,
                                        Err(format!("读取元数据文件任务异常: {}", e)),
                                    ));
                                }
                            }
                        }
                    };
                    if ctrl.is_cancelled() {
                        return None;
                    }
                    hub.pool()
                        .upload_metadata_file_pooled_controlled(
                            pool_ctx,
                            MetadataUploadSpec {
                                drive_id: &item.drive_id,
                                parent_id: &item.parent_id,
                                existing_file_id: item.existing_file_id.as_deref(),
                                file_name: &item.file_name,
                                content: &bytes,
                                control: Some(ctrl.as_ref()),
                            },
                        )
                        .await
                };

                if ctrl.is_cancelled() && upload_res.is_err() {
                    return None;
                }
                match upload_res {
                    Ok(up_node) => Some((item.rel_path, Ok(up_node))),
                    Err(e) => Some((item.rel_path, Err(e.to_string()))),
                }
            });
        }

        if was_cancelled {
            batch_ctrl.cancel();
            join_set.abort_all();
        }

        while !join_set.is_empty() {
            let join_res = if was_cancelled {
                join_set.join_next().await
            } else {
                tokio::select! {
                    biased;
                    _ = effective_ctrl.cancelled() => {
                        was_cancelled = true;
                        batch_ctrl.cancel();
                        join_set.abort_all();
                        continue;
                    }
                    res = join_set.join_next() => res,
                }
            };
            let Some(join_res) = join_res else {
                break;
            };
            match join_res {
                Ok(Some((rel_path, res))) => match res {
                    Ok(node) => uploaded_items.push((rel_path, node)),
                    Err(err) => errors.push((rel_path, err)),
                },
                Ok(None) => {}
                Err(join_err) if join_err.is_cancelled() => {}
                Err(join_err) => {
                    crate::metrics::record_join_error("metadata_upload", join_err, None);
                }
            }
        }
        cancel_guard.disarm();

        if effective_ctrl.is_cancelled() {
            was_cancelled = true;
        }

        if opts.upsert_node_immediately && !uploaded_items.is_empty() {
            let nodes: Vec<CloudNode> = uploaded_items
                .iter()
                .map(|(_, node)| node.clone())
                .collect();
            let _ = self
                .db
                .run_blocking_write(move |db| db.record_self_uploads_and_upsert_nodes(&nodes))
                .await;
        }

        MetaUploadOutcome {
            was_cancelled,
            uploaded_items,
            errors,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;

    fn sample_node(id: &str, name: &str) -> CloudNode {
        CloudNode {
            id: id.to_string(),
            drive_id: "drv_test".to_string(),
            parent_id: "parent_1".to_string(),
            name: name.to_string(),
            mime_type: "application/xml".to_string(),
            is_dir: false,
            size: 12,
            md5_checksum: String::new(),
            modified_time: 100,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        }
    }

    #[tokio::test]
    async fn test_download_batch_dedup_local_mount_and_progress_callback() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("meta_pipe.db")).unwrap();
        let hub = GoogleDriveHub::new("", 20.0).unwrap();
        let pipeline = MetadataTransferPipeline::new(hub, db);

        let mount_root = tmp.path().join("mount");
        let dst_root = tmp.path().join("dst");
        std::fs::create_dir_all(mount_root.join("ShowA")).unwrap();
        std::fs::write(mount_root.join("ShowA/poster.nfo"), b"<nfo>ok</nfo>").unwrap();

        let dst = dst_root.join("ShowA/poster.nfo");
        let item = MetaDownloadItem {
            node: sample_node("f1", "poster.nfo"),
            full_cp: "/Drive/ShowA/poster.nfo".into(),
            rel_path: "ShowA/poster.nfo".into(),
            dst: dst.clone(),
            dst_display: dst.to_string_lossy().to_string(),
            local_mount_root: mount_root.to_string_lossy().to_string(),
            use_local_mount: true,
            is_overwrite: false,
        };
        let dup_item = MetaDownloadItem {
            node: sample_node("f2", "poster.nfo"),
            ..item.clone()
        };

        let progress_calls: Arc<Mutex<Vec<(usize, usize)>>> = Arc::new(Mutex::new(Vec::new()));
        let progress_calls_cb = Arc::clone(&progress_calls);

        let read_pool = MetaReadPool {
            accounts: Arc::new(Vec::new()),
            pool_key: "pool_local".into(),
            strategy: PoolScheduleStrategy::RoundRobin,
            cooldown_base_secs: 5,
        };

        let outcome = pipeline
            .download_batch(
                vec![item, dup_item],
                &read_pool,
                MetaDownloadOptions {
                    drive_id: "drv_test".into(),
                    concurrency: 2,
                    control: None,
                    stream_to_path: false,
                    local_mount_resolver: None,
                    on_rate_limit_backoff: None,
                    on_progress: Some(Arc::new(move |done, total, _cap| {
                        progress_calls_cb.lock().push((done, total));
                    })),
                },
            )
            .await;

        assert!(!outcome.was_cancelled);
        assert_eq!(outcome.downloaded, 1);
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        assert_eq!(outcome.events.len(), 2);
        assert!(outcome.events[0].is_some());
        assert!(outcome.events[1].is_none());
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "<nfo>ok</nfo>");
        assert_eq!(*progress_calls.lock(), vec![(1, 1)]);
    }

    #[tokio::test]
    async fn test_download_batch_respects_job_control_cancellation() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("meta_cancel.db")).unwrap();
        let hub = GoogleDriveHub::new("", 20.0).unwrap();
        let pipeline = MetadataTransferPipeline::new(hub, db);

        let ctrl = Arc::new(JobControl::new());
        ctrl.cancel();

        let dst = tmp.path().join("dst/cancel.nfo");
        let item = MetaDownloadItem {
            node: sample_node("f_cancel", "cancel.nfo"),
            full_cp: "/Drive/cancel.nfo".into(),
            rel_path: "cancel.nfo".into(),
            dst: dst.clone(),
            dst_display: dst.to_string_lossy().to_string(),
            local_mount_root: tmp.path().to_string_lossy().to_string(),
            use_local_mount: true,
            is_overwrite: false,
        };
        let read_pool = MetaReadPool {
            accounts: Arc::new(Vec::new()),
            pool_key: "pool_cancel".into(),
            strategy: PoolScheduleStrategy::RoundRobin,
            cooldown_base_secs: 5,
        };

        let outcome = pipeline
            .download_batch(
                vec![item],
                &read_pool,
                MetaDownloadOptions {
                    drive_id: "drv_test".into(),
                    concurrency: 2,
                    control: Some(ctrl),
                    stream_to_path: false,
                    local_mount_resolver: None,
                    on_rate_limit_backoff: None,
                    on_progress: None,
                },
            )
            .await;

        assert!(outcome.was_cancelled);
        assert_eq!(outcome.downloaded, 0);
        assert!(!dst.exists());
    }

    #[tokio::test]
    async fn test_download_batch_local_mount_rejects_traversal_before_resolver() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("meta_traversal.db")).unwrap();
        let hub = GoogleDriveHub::new("", 20.0).unwrap();
        let pipeline = MetadataTransferPipeline::new(hub, db);

        let mount_root = tmp.path().join("mount");
        let dst_root = tmp.path().join("dst");
        std::fs::create_dir_all(&mount_root).unwrap();
        std::fs::write(tmp.path().join("secret.nfo"), b"<nfo>secret</nfo>").unwrap();

        let dst = dst_root.join("escaped.nfo");
        let item = MetaDownloadItem {
            node: sample_node("f_trav", "secret.nfo"),
            full_cp: "/Drive/../secret.nfo".into(),
            rel_path: "../secret.nfo".into(),
            dst: dst.clone(),
            dst_display: dst.to_string_lossy().to_string(),
            local_mount_root: mount_root.to_string_lossy().to_string(),
            use_local_mount: true,
            is_overwrite: false,
        };

        let resolver_calls = Arc::new(AtomicUsize::new(0));
        let resolver_calls_cb = Arc::clone(&resolver_calls);
        let progress_calls: Arc<Mutex<Vec<(usize, usize)>>> = Arc::new(Mutex::new(Vec::new()));
        let progress_calls_cb = Arc::clone(&progress_calls);

        let read_pool = MetaReadPool {
            accounts: Arc::new(Vec::new()),
            pool_key: "pool_trav".into(),
            strategy: PoolScheduleStrategy::RoundRobin,
            cooldown_base_secs: 5,
        };

        let outcome = pipeline
            .download_batch(
                vec![item],
                &read_pool,
                MetaDownloadOptions {
                    drive_id: "drv_test".into(),
                    concurrency: 2,
                    control: None,
                    stream_to_path: false,
                    local_mount_resolver: Some(Arc::new(move |p| {
                        resolver_calls_cb.fetch_add(1, Ordering::SeqCst);
                        Ok(p.to_path_buf())
                    })),
                    on_rate_limit_backoff: None,
                    on_progress: Some(Arc::new(move |done, total, _cap| {
                        progress_calls_cb.lock().push((done, total));
                    })),
                },
            )
            .await;

        assert!(!outcome.was_cancelled);
        assert_eq!(outcome.downloaded, 0);
        assert!(outcome.succeeded_items.is_empty());
        assert_eq!(outcome.errors.len(), 1);
        assert_eq!(outcome.errors[0].0, "../secret.nfo");
        assert_eq!(resolver_calls.load(Ordering::SeqCst), 0);
        assert!(!dst.exists());
        assert_eq!(*progress_calls.lock(), vec![(1, 1)]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_download_batch_local_mount_rejects_symlink_escape_before_resolver() {
        use std::os::unix::fs::symlink;

        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("meta_symlink.db")).unwrap();
        let hub = GoogleDriveHub::new("", 20.0).unwrap();
        let pipeline = MetadataTransferPipeline::new(hub, db);

        let mount_root = tmp.path().join("mount");
        let outside_dir = tmp.path().join("outside");
        let dst_root = tmp.path().join("dst");
        std::fs::create_dir_all(&mount_root).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();
        let outside_file = outside_dir.join("leak.nfo");
        std::fs::write(&outside_file, b"<nfo>outside</nfo>").unwrap();
        symlink(&outside_file, mount_root.join("escape.nfo")).unwrap();

        let dst = dst_root.join("escape.nfo");
        let item = MetaDownloadItem {
            node: sample_node("f_sym", "escape.nfo"),
            full_cp: "/Drive/escape.nfo".into(),
            rel_path: "escape.nfo".into(),
            dst: dst.clone(),
            dst_display: dst.to_string_lossy().to_string(),
            local_mount_root: mount_root.to_string_lossy().to_string(),
            use_local_mount: true,
            is_overwrite: false,
        };

        let resolver_calls = Arc::new(AtomicUsize::new(0));
        let resolver_calls_cb = Arc::clone(&resolver_calls);
        let progress_calls: Arc<Mutex<Vec<(usize, usize)>>> = Arc::new(Mutex::new(Vec::new()));
        let progress_calls_cb = Arc::clone(&progress_calls);

        let read_pool = MetaReadPool {
            accounts: Arc::new(Vec::new()),
            pool_key: "pool_sym".into(),
            strategy: PoolScheduleStrategy::RoundRobin,
            cooldown_base_secs: 5,
        };

        let outcome = pipeline
            .download_batch(
                vec![item],
                &read_pool,
                MetaDownloadOptions {
                    drive_id: "drv_test".into(),
                    concurrency: 2,
                    control: None,
                    stream_to_path: false,
                    local_mount_resolver: Some(Arc::new(move |p| {
                        resolver_calls_cb.fetch_add(1, Ordering::SeqCst);
                        Ok(p.to_path_buf())
                    })),
                    on_rate_limit_backoff: None,
                    on_progress: Some(Arc::new(move |done, total, _cap| {
                        progress_calls_cb.lock().push((done, total));
                    })),
                },
            )
            .await;

        assert!(!outcome.was_cancelled);
        assert_eq!(outcome.downloaded, 0);
        assert!(outcome.succeeded_items.is_empty());
        assert_eq!(outcome.errors.len(), 1);
        assert_eq!(outcome.errors[0].0, "escape.nfo");
        assert_eq!(resolver_calls.load(Ordering::SeqCst), 0);
        assert!(!dst.exists());
        assert_eq!(*progress_calls.lock(), vec![(1, 1)]);
    }

    #[tokio::test]
    async fn test_download_batch_local_mount_invokes_custom_resolver() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("meta_resolver.db")).unwrap();
        let hub = GoogleDriveHub::new("", 20.0).unwrap();
        let pipeline = MetadataTransferPipeline::new(hub, db);

        let mount_root = tmp.path().join("mount");
        let resolved_root = tmp.path().join("resolved");
        let dst_root = tmp.path().join("dst");
        std::fs::create_dir_all(mount_root.join("ShowB")).unwrap();
        std::fs::create_dir_all(&resolved_root).unwrap();
        std::fs::write(mount_root.join("ShowB/tvshow.nfo"), b"<nfo>original</nfo>").unwrap();
        let redirected_src = resolved_root.join("redirected.nfo");
        std::fs::write(&redirected_src, b"<nfo>resolved</nfo>").unwrap();

        let dst = dst_root.join("ShowB/tvshow.nfo");
        let item = MetaDownloadItem {
            node: sample_node("f_res", "tvshow.nfo"),
            full_cp: "/Drive/ShowB/tvshow.nfo".into(),
            rel_path: "ShowB/tvshow.nfo".into(),
            dst: dst.clone(),
            dst_display: dst.to_string_lossy().to_string(),
            local_mount_root: mount_root.to_string_lossy().to_string(),
            use_local_mount: true,
            is_overwrite: false,
        };

        let seen_raw: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_raw_cb = Arc::clone(&seen_raw);
        let redirected_for_cb = redirected_src.clone();

        let read_pool = MetaReadPool {
            accounts: Arc::new(Vec::new()),
            pool_key: "pool_res".into(),
            strategy: PoolScheduleStrategy::RoundRobin,
            cooldown_base_secs: 5,
        };

        let outcome = pipeline
            .download_batch(
                vec![item],
                &read_pool,
                MetaDownloadOptions {
                    drive_id: "drv_test".into(),
                    concurrency: 2,
                    control: None,
                    stream_to_path: false,
                    local_mount_resolver: Some(Arc::new(move |raw_src| {
                        seen_raw_cb.lock().push(raw_src.to_path_buf());
                        Ok(redirected_for_cb.clone())
                    })),
                    on_rate_limit_backoff: None,
                    on_progress: None,
                },
            )
            .await;

        assert!(!outcome.was_cancelled);
        assert_eq!(outcome.downloaded, 1);
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        assert_eq!(
            std::fs::read_to_string(&dst).unwrap(),
            "<nfo>resolved</nfo>"
        );
        let recorded = seen_raw.lock();
        assert_eq!(recorded.len(), 1);
        assert!(recorded[0].ends_with(Path::new("ShowB").join("tvshow.nfo")));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn test_download_batch_local_mount_does_not_starve_single_worker_runtime() {
        use std::sync::atomic::AtomicBool;
        use std::time::Instant;

        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("meta_non_starve.db")).unwrap();
        let hub = GoogleDriveHub::new("", 20.0).unwrap();
        let pipeline = MetadataTransferPipeline::new(hub, db);

        let mount_root = tmp.path().join("mount");
        let dst_root = tmp.path().join("dst");
        let item_count = 500usize;
        let mut items = Vec::with_capacity(item_count);

        for i in 0..item_count {
            let rel_dir = format!("l0/l1/l2/l3/l4/l5/group_{}/sub_{}", i / 25, i % 25);
            let rel_path = format!("{}/meta_{}.nfo", rel_dir, i);
            let src_dir = mount_root.join(&rel_dir);
            std::fs::create_dir_all(&src_dir).unwrap();
            std::fs::write(src_dir.join(format!("meta_{}.nfo", i)), b"<nfo>ok</nfo>").unwrap();

            let dst = dst_root.join(&rel_path);
            items.push(MetaDownloadItem {
                node: sample_node(&format!("f_{}", i), &format!("meta_{}.nfo", i)),
                full_cp: format!("/Drive/{}", rel_path),
                rel_path,
                dst: dst.clone(),
                dst_display: dst.to_string_lossy().to_string(),
                local_mount_root: mount_root.to_string_lossy().to_string(),
                use_local_mount: true,
                is_overwrite: false,
            });
        }

        let read_pool = MetaReadPool {
            accounts: Arc::new(Vec::new()),
            pool_key: "pool_non_starve".into(),
            strategy: PoolScheduleStrategy::RoundRobin,
            cooldown_base_secs: 5,
        };

        let stop = Arc::new(AtomicBool::new(false));
        let stop_probe = Arc::clone(&stop);
        let probe_handle = tokio::spawn(async move {
            let mut latencies_us: Vec<u64> = Vec::new();
            while !stop_probe.load(Ordering::Relaxed) {
                let target = Duration::from_millis(2);
                let started = Instant::now();
                tokio::time::sleep(target).await;
                let elapsed = started.elapsed();
                let overshoot_us = elapsed.saturating_sub(target).as_micros() as u64;
                latencies_us.push(overshoot_us);
            }
            latencies_us
        });

        let outcome = pipeline
            .download_batch(
                items,
                &read_pool,
                MetaDownloadOptions {
                    drive_id: "drv_test".into(),
                    concurrency: 16,
                    control: None,
                    stream_to_path: false,
                    local_mount_resolver: None,
                    on_rate_limit_backoff: None,
                    on_progress: None,
                },
            )
            .await;

        stop.store(true, Ordering::Relaxed);
        let latencies_us = probe_handle.await.unwrap();

        assert!(!outcome.was_cancelled);
        assert_eq!(outcome.downloaded, item_count);
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        assert!(
            !latencies_us.is_empty(),
            "2ms sleep probe should tick while local-mount download_batch runs"
        );
    }

    #[test]
    fn test_atomic_copy_file_cancellable_stops_and_cleans_tmp() {
        let tmp = tempfile::TempDir::new().unwrap();
        let src = tmp.path().join("big.bin");
        let dst = tmp.path().join("out").join("big.bin");
        std::fs::write(&src, vec![0xABu8; COPY_CHUNK_BYTES * 3 + 17]).unwrap();

        let ctrl = JobControl::new();
        ctrl.cancel();

        let err = atomic_copy_file(&src, &dst, Some(&ctrl)).expect_err("cancelled copy must fail");
        assert!(
            err.to_string().contains("取消"),
            "unexpected error: {}",
            err
        );
        assert!(
            !dst.exists(),
            "destination file must not exist after cancel"
        );

        let ok_ctrl = JobControl::new();
        atomic_copy_file(&src, &dst, Some(&ok_ctrl)).unwrap();
        assert_eq!(
            std::fs::read(&dst).unwrap().len(),
            COPY_CHUNK_BYTES * 3 + 17
        );

        let leftover_tmps: Vec<_> = std::fs::read_dir(dst.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(crate::path_utils::ATOMIC_TMP_FILE_PREFIX)
            })
            .collect();
        assert!(
            leftover_tmps.is_empty(),
            "no temporary files should remain: {:?}",
            leftover_tmps
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_download_batch_drop_aborts_join_set_tasks_and_cancels_copy() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("meta_drop.db")).unwrap();
        let hub = GoogleDriveHub::new("", 20.0).unwrap();
        let pipeline = MetadataTransferPipeline::new(hub, db);

        let mount_root = tmp.path().join("mount");
        let dst_root = tmp.path().join("dst");
        std::fs::create_dir_all(&mount_root).unwrap();
        for i in 0..4 {
            std::fs::write(
                mount_root.join(format!("item_{}.nfo", i)),
                vec![0x55u8; COPY_CHUNK_BYTES * 2],
            )
            .unwrap();
        }

        let items: Vec<MetaDownloadItem> = (0..4)
            .map(|i| {
                let rel_path = format!("item_{}.nfo", i);
                let dst = dst_root.join(&rel_path);
                MetaDownloadItem {
                    node: sample_node(&format!("f_{}", i), &rel_path),
                    full_cp: format!("/Drive/{}", rel_path),
                    rel_path,
                    dst: dst.clone(),
                    dst_display: dst.to_string_lossy().to_string(),
                    local_mount_root: mount_root.to_string_lossy().to_string(),
                    use_local_mount: true,
                    is_overwrite: false,
                }
            })
            .collect();

        let read_pool = MetaReadPool {
            accounts: Arc::new(Vec::new()),
            pool_key: "pool_drop".into(),
            strategy: PoolScheduleStrategy::RoundRobin,
            cooldown_base_secs: 5,
        };

        let entered = Arc::new(tokio::sync::Notify::new());
        let entered_cb = Arc::clone(&entered);
        let release = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let release_cb = Arc::clone(&release);
        let completed_count = Arc::new(AtomicUsize::new(0));
        let completed_cb = Arc::clone(&completed_count);

        let dl_fut = pipeline.download_batch(
            items,
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv_test".into(),
                concurrency: 1,
                control: None,
                stream_to_path: false,
                local_mount_resolver: Some(Arc::new(move |p| {
                    entered_cb.notify_one();
                    while !release_cb.load(Ordering::Acquire) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Ok(p.to_path_buf())
                })),
                on_rate_limit_backoff: None,
                on_progress: Some(Arc::new(move |_done, _total, _cap| {
                    completed_cb.fetch_add(1, Ordering::SeqCst);
                })),
            },
        );

        let mut pinned = Box::pin(dl_fut);
        tokio::select! {
            _ = &mut pinned => panic!("download_batch should still be waiting on resolver"),
            _ = entered.notified() => {}
        }

        // Drop the download_batch future mid-transfer; JoinSet must abort remaining
        // tasks and CancelOnDrop must cancel batch_ctrl before atomic_copy_file runs.
        drop(pinned);
        release.store(true, Ordering::Release);
        tokio::time::sleep(Duration::from_millis(120)).await;

        assert_eq!(
            completed_count.load(Ordering::SeqCst),
            0,
            "aborted JoinSet tasks must not report progress after drop"
        );
        for i in 0..4 {
            assert!(
                !dst_root.join(format!("item_{}.nfo", i)).exists(),
                "item_{}.nfo must not be published after download_batch drop",
                i
            );
        }
    }

    fn test_google_account(id: &str) -> GoogleAccount {
        GoogleAccount {
            id: id.into(),
            name: id.into(),
            email: format!("{}@example.com", id),
            auth_type: crate::models::GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(200.0),
            enabled: true,
            read_only_lock: true,
            created_at: chrono::Utc::now(),
        }
    }

    #[tokio::test]
    async fn test_download_batch_stream_to_path_fail_fast_failover_and_rate_limit_backoff() {
        use axum::http::{HeaderMap, StatusCode};
        use axum::response::IntoResponse;
        use axum::routing::get;
        use std::sync::atomic::AtomicBool;
        use std::time::Instant;

        let a1_hits = Arc::new(AtomicUsize::new(0));
        let a2_hits = Arc::new(AtomicUsize::new(0));
        let throttle_all = Arc::new(AtomicBool::new(false));

        let a1_srv = a1_hits.clone();
        let a2_srv = a2_hits.clone();
        let throttle_srv = throttle_all.clone();

        let router = axum::Router::new().route(
            "/drive/v3/files/:id",
            get(move |headers: HeaderMap| {
                let h1 = a1_srv.clone();
                let h2 = a2_srv.clone();
                let all_429 = throttle_srv.clone();
                async move {
                    let auth = headers
                        .get(axum::http::header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    if auth == "Bearer tok-meta-1" {
                        h1.fetch_add(1, Ordering::SeqCst);
                        return (
                            StatusCode::TOO_MANY_REQUESTS,
                            r#"{"error":{"message":"rateLimitExceeded"}}"#,
                        )
                            .into_response();
                    }
                    h2.fetch_add(1, Ordering::SeqCst);
                    if all_429.load(Ordering::SeqCst) {
                        return (
                            StatusCode::TOO_MANY_REQUESTS,
                            r#"{"error":{"message":"rateLimitExceeded"}}"#,
                        )
                            .into_response();
                    }
                    (StatusCode::OK, b"<nfo>streamed</nfo>".to_vec()).into_response()
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        let base_url = format!("http://{}", addr);

        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("meta_stream_pool.db")).unwrap();
        let hub = GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
        // Large inner backoff ensures any accidental inner sleep fails timing checks.
        hub.set_retry_backoff_ms(5_000);
        hub.pool()
            .set_max_pool_cooldown_wait(Duration::from_millis(50));

        let a1 = test_google_account("meta-a1");
        let a2 = test_google_account("meta-a2");
        hub.auth().seed_access_token(&a1.id, "tok-meta-1");
        hub.auth().seed_access_token(&a2.id, "tok-meta-2");
        let read_pool = MetaReadPool {
            accounts: Arc::new(vec![a1.clone(), a2.clone()]),
            pool_key: "pool_meta_stream".into(),
            strategy: PoolScheduleStrategy::Failover,
            cooldown_base_secs: 60,
        };
        let pipeline = MetadataTransferPipeline::new(hub.clone(), db);

        // Single throttled account fails over immediately to healthy account with stream_to_path.
        let dst_ok = tmp.path().join("ok_batch");
        let ok_items: Vec<MetaDownloadItem> = (0..4)
            .map(|i| {
                let rel_path = format!("Show/ep_{}.nfo", i);
                let dst = dst_ok.join(&rel_path);
                MetaDownloadItem {
                    node: sample_node(&format!("f_ok_{}", i), &format!("ep_{}.nfo", i)),
                    full_cp: format!("/Drive/{}", rel_path),
                    rel_path,
                    dst: dst.clone(),
                    dst_display: dst.to_string_lossy().to_string(),
                    local_mount_root: String::new(),
                    use_local_mount: false,
                    is_overwrite: false,
                }
            })
            .collect();

        let started_ok = Instant::now();
        let ok_outcome = pipeline
            .download_batch(
                ok_items,
                &read_pool,
                MetaDownloadOptions {
                    drive_id: "drv_test".into(),
                    concurrency: 4,
                    control: None,
                    stream_to_path: true,
                    local_mount_resolver: None,
                    on_rate_limit_backoff: None,
                    on_progress: None,
                },
            )
            .await;
        let elapsed_ok = started_ok.elapsed();

        assert!(!ok_outcome.was_cancelled);
        assert_eq!(ok_outcome.downloaded, 4);
        assert!(ok_outcome.errors.is_empty(), "{:?}", ok_outcome.errors);
        assert!(
            elapsed_ok < Duration::from_secs(2),
            "fail-fast failover batch must not sleep for inner backoff (took {:?})",
            elapsed_ok
        );
        let snap_a1 = hub
            .pool()
            .get_account_health_snapshots(&read_pool.accounts)
            .into_iter()
            .find(|s| s.account_id == a1.id)
            .unwrap();
        assert_eq!(snap_a1.status, "cooling");

        // When all pooled accounts return 429, batch fails fast and triggers on_rate_limit_backoff.
        hub.reset_accounts_health(&[a1.id.clone(), a2.id.clone()]);
        hub.auth().seed_access_token(&a1.id, "tok-meta-1");
        hub.auth().seed_access_token(&a2.id, "tok-meta-2");
        throttle_all.store(true, Ordering::SeqCst);
        let backoff_events: Arc<Mutex<Vec<(usize, usize)>>> = Arc::new(Mutex::new(Vec::new()));
        let backoff_cb = Arc::clone(&backoff_events);

        let dst_rl = tmp.path().join("rl_batch");
        let rl_items: Vec<MetaDownloadItem> = (0..4)
            .map(|i| {
                let rel_path = format!("Show/rl_{}.nfo", i);
                let dst = dst_rl.join(&rel_path);
                MetaDownloadItem {
                    node: sample_node(&format!("f_rl_{}", i), &format!("rl_{}.nfo", i)),
                    full_cp: format!("/Drive/{}", rel_path),
                    rel_path,
                    dst: dst.clone(),
                    dst_display: dst.to_string_lossy().to_string(),
                    local_mount_root: String::new(),
                    use_local_mount: false,
                    is_overwrite: false,
                }
            })
            .collect();

        let started_rl = Instant::now();
        let rl_outcome = pipeline
            .download_batch(
                rl_items,
                &read_pool,
                MetaDownloadOptions {
                    drive_id: "drv_test".into(),
                    concurrency: 4,
                    control: None,
                    stream_to_path: true,
                    local_mount_resolver: None,
                    on_rate_limit_backoff: Some(Arc::new(move |prev, next| {
                        backoff_cb.lock().push((prev, next));
                    })),
                    on_progress: None,
                },
            )
            .await;
        let elapsed_rl = started_rl.elapsed();

        assert!(!rl_outcome.was_cancelled);
        assert_eq!(rl_outcome.downloaded, 0);
        assert_eq!(rl_outcome.errors.len(), 4);
        assert!(
            elapsed_rl < Duration::from_secs(2),
            "all-429 stream_to_path batch must fail fast without inner sleep (took {:?})",
            elapsed_rl
        );
        for (_, err_msg) in &rl_outcome.errors {
            assert_eq!(
                crate::gdrive::classify_error(err_msg),
                PoolErrorKind::RateLimited,
                "unexpected error classification: {}",
                err_msg
            );
        }
        assert_eq!(
            *backoff_events.lock(),
            vec![(4, 2)],
            "on_rate_limit_backoff must fire promptly when all pooled accounts are rate-limited"
        );
    }

    #[test]
    fn test_upload_preload_budget_enforces_per_file_and_batch_caps() {
        let tmp = tempfile::tempdir().unwrap();
        let small_a = tmp.path().join("a.nfo");
        let small_b = tmp.path().join("b.nfo");
        let small_c = tmp.path().join("c.nfo");
        let oversized = tmp.path().join("track.sup");
        let tiny = tmp.path().join("tiny.nfo");

        std::fs::write(&small_a, vec![b'a'; 60]).unwrap();
        std::fs::write(&small_b, vec![b'b'; 60]).unwrap();
        std::fs::write(&small_c, vec![b'c'; 60]).unwrap();
        std::fs::write(&oversized, vec![b'x'; 80]).unwrap();
        std::fs::write(&tiny, vec![b't'; 10]).unwrap();

        let mut budget = UploadPreloadBudget::new(64, 130);

        // Oversized single file exceeds per-file cap (80 > 64): falls back to None without
        // consuming the cumulative batch budget.
        assert!(budget.try_preload_file(&oversized).is_none());
        assert_eq!(budget.remaining_bytes(), 130);

        // First two small files fit within both per-file (60 <= 64) and batch (120 <= 130) caps.
        assert_eq!(budget.try_preload_file(&small_a).unwrap(), vec![b'a'; 60]);
        assert_eq!(budget.remaining_bytes(), 70);
        assert_eq!(budget.try_preload_file(&small_b).unwrap(), vec![b'b'; 60]);
        assert_eq!(budget.remaining_bytes(), 10);

        // Third 60-byte file exceeds remaining batch budget (60 > 10): falls back to None.
        assert!(budget.try_preload_file(&small_c).is_none());
        assert_eq!(budget.remaining_bytes(), 10);

        // A tiny file that still fits the remaining 10 bytes succeeds and exhausts the budget.
        assert_eq!(budget.try_preload_file(&tiny).unwrap(), vec![b't'; 10]);
        assert_eq!(budget.remaining_bytes(), 0);

        // Once exhausted, even a 0-byte file falls back to None.
        let empty = tmp.path().join("empty.nfo");
        std::fs::write(&empty, b"").unwrap();
        assert!(budget.try_preload_file(&empty).is_none());
    }

    #[tokio::test]
    async fn test_upload_batch_cancellation_aborts_inflight_tasks_promptly() {
        use axum::http::StatusCode;
        use axum::routing::post;
        use axum::Router;
        use std::time::Instant;

        let entered = Arc::new(tokio::sync::Notify::new());
        let entered_srv = Arc::clone(&entered);
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = Arc::clone(&hits);
        let router = Router::new().route(
            "/upload/drive/v3/files",
            post(move || {
                let entered = Arc::clone(&entered_srv);
                let hits = Arc::clone(&hits_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    entered.notify_one();
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    (StatusCode::OK, r#"{"id":"late"}"#)
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        let base_url = format!("http://{}", addr);

        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("meta_upload_cancel.db")).unwrap();
        let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
        let mut acc = test_google_account("meta-up-cancel");
        acc.read_only_lock = false;
        hub.seed_test_access_token(&acc.id, "tok-up-cancel");

        let mut items = Vec::new();
        for i in 0..4 {
            let src = tmp.path().join(format!("item_{}.nfo", i));
            std::fs::write(&src, b"<nfo>payload</nfo>").unwrap();
            items.push(MetaUploadItem {
                drive_id: "drv_test".into(),
                parent_id: "p1".into(),
                existing_file_id: None,
                file_name: format!("item_{}.nfo", i),
                rel_path: format!("Show/item_{}.nfo", i),
                src,
                preloaded_bytes: None,
            });
        }
        let write_pool = MetaWritePool {
            accounts: Arc::new(vec![acc]),
            pool_key: "pool_up_cancel".into(),
            strategy: PoolScheduleStrategy::Failover,
            cooldown_base_secs: 60,
        };
        let pipeline = MetadataTransferPipeline::new(hub, db);
        let ctrl = Arc::new(JobControl::new());
        let ctrl_c = Arc::clone(&ctrl);
        let entered_c = Arc::clone(&entered);
        tokio::spawn(async move {
            entered_c.notified().await;
            ctrl_c.cancel();
        });

        let started = Instant::now();
        let outcome = pipeline
            .upload_batch(
                items,
                &write_pool,
                MetaUploadOptions {
                    concurrency: 2,
                    use_resumable: false,
                    upsert_node_immediately: false,
                    control: Some(ctrl),
                },
            )
            .await;

        assert!(
            outcome.was_cancelled,
            "upload_batch must mark was_cancelled"
        );
        assert!(outcome.uploaded_items.is_empty());
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "upload_batch must abort in-flight uploads promptly (elapsed {:?})",
            started.elapsed()
        );
        assert!(hits.load(Ordering::SeqCst) >= 1);
    }
}
