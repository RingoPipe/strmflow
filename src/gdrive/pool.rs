use super::{GoogleDriveHub, PoolState};
use crate::models::{CloudNode, GoogleAccount, PoolScheduleStrategy};
use anyhow::{anyhow, bail, Result};
use parking_lot::Mutex;
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// RAII guard tracking inflight count & latency for a single account call.
pub struct AccountCallGuard {
    pub(in crate::gdrive) pool: Arc<Mutex<PoolState>>,
    pub(in crate::gdrive) account_id: String,
    pub(in crate::gdrive) started_at: Instant,
    pub(in crate::gdrive) completed: bool,
}

impl AccountCallGuard {
    pub fn mark_success(mut self) {
        self.completed = true;
        let elapsed = self.started_at.elapsed();
        let ms = elapsed.as_secs_f64() * 1000.0;
        crate::metrics::record_gdrive_api_call("success", elapsed);
        let mut pool = self.pool.lock();
        let st = pool.health.entry(self.account_id.clone()).or_default();
        st.inflight = st.inflight.saturating_sub(1);
        st.total_requests += 1;
        st.consecutive_failures = 0;
        st.dead_reason = None;
        st.avg_latency_ms = if st.avg_latency_ms <= 0.1 {
            ms
        } else {
            st.avg_latency_ms * 0.75 + ms * 0.25
        };
    }

    pub fn mark_error(mut self) {
        self.completed = true;
        let elapsed = self.started_at.elapsed();
        crate::metrics::record_gdrive_api_call("error", elapsed);
        let mut pool = self.pool.lock();
        let st = pool.health.entry(self.account_id.clone()).or_default();
        st.inflight = st.inflight.saturating_sub(1);
        st.total_requests += 1;
        st.total_errors += 1;
        st.consecutive_failures = st.consecutive_failures.saturating_add(1);
    }
}

impl Drop for AccountCallGuard {
    fn drop(&mut self) {
        if !self.completed {
            crate::metrics::record_gdrive_api_call("aborted", self.started_at.elapsed());
            let mut pool = self.pool.lock();
            if let Some(st) = pool.health.get_mut(&self.account_id) {
                st.inflight = st.inflight.saturating_sub(1);
            }
        }
    }
}

/// Borrowed scheduling context shared across pooled Google Drive operations.
#[derive(Clone, Copy)]
pub struct PoolCallCtx<'a> {
    pub candidates: &'a [GoogleAccount],
    pub pool_key: &'a str,
    pub strategy: PoolScheduleStrategy,
    pub cooldown_base_secs: u64,
}

pub const DEFAULT_DRIVE_DENIAL_TTL: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolErrorKind {
    RateLimited,
    DailyQuota,
    DownloadQuota,
    AuthDead,
    DriveDenied,
    WriteDenied,
    Transient,
    Fatal,
}

pub(in crate::gdrive) struct PooledCallOptions<'a> {
    pub pool_key: &'a str,
    pub strategy: PoolScheduleStrategy,
    pub cooldown_base_secs: u64,
    pub drive_id: &'a str,
    pub max_attempt_cap: usize,
    pub require_writable: bool,
    pub record_drive_denied: bool,
    pub empty_pool_msg: &'a str,
    pub download_quota_file_id: Option<&'a str>,
}

impl GoogleDriveHub {
    pub fn classify_error(err_msg: &str) -> PoolErrorKind {
        Self::classify_error_for_op(err_msg, false)
    }

    fn is_not_found_error(err_msg: &str) -> bool {
        let low = err_msg.to_ascii_lowercase();
        low.contains("http 404") || low.contains("(404") || low.contains("teamdrivefilenotfound")
    }

    pub fn classify_error_for_op(err_msg: &str, require_write: bool) -> PoolErrorKind {
        let low = err_msg.to_ascii_lowercase();
        if low.contains("invalid_grant")
            || low.contains("unauthorized_client")
            || low.contains("invalid_client")
            || low.contains("token refresh failed (400")
            || low.contains("token refresh failed (401")
            || low.contains("http 401")
            || low.contains("(401")
            || low.contains("令牌刷新失败 (http 400")
            || low.contains("令牌刷新失败 (http 401")
        {
            return PoolErrorKind::AuthDead;
        }
        if low.contains("downloadquotaexceeded") {
            return PoolErrorKind::DownloadQuota;
        }
        if low.contains("dailylimitexceeded") {
            return PoolErrorKind::DailyQuota;
        }
        if low.contains("ratelimitexceeded")
            || low.contains("userratelimitexceeded")
            || low.contains("http 429")
            || low.contains("(429")
        {
            return PoolErrorKind::RateLimited;
        }
        let is_forbidden = low.contains("http 403")
            || low.contains("(403")
            || low.contains("insufficientfilepermissions");
        let is_not_found = low.contains("http 404")
            || low.contains("(404")
            || low.contains("teamdrivefilenotfound");
        if require_write {
            if is_forbidden {
                return PoolErrorKind::WriteDenied;
            }
            // Write HTTP 404 (missing file or expired upload session) must not poison drive state.
            if is_not_found {
                return PoolErrorKind::Fatal;
            }
        } else if is_forbidden || is_not_found {
            return PoolErrorKind::DriveDenied;
        }
        if low.contains("http 5")
            || low.contains("(500")
            || low.contains("(502")
            || low.contains("(503")
            || low.contains("(504")
            || low.contains("timed out")
            || low.contains("timeout")
            || low.contains("connection")
            || low.contains("interrupted")
            || low.contains("unexpected eof")
            || low.contains("incomplete")
            || low.contains("reset by peer")
            || low.contains("broken pipe")
            || low.contains("network error")
            || low.contains("error sending request")
        {
            return PoolErrorKind::Transient;
        }
        PoolErrorKind::Fatal
    }

    pub fn record_pool_error(
        &self,
        account_id: &str,
        drive_id: &str,
        kind: PoolErrorKind,
        cooldown_base_secs: u64,
        raw_err: &str,
    ) {
        crate::metrics::record_gdrive_pool_error(kind);
        {
            let denial_ttl = self.drive_denial_ttl();
            let now = Instant::now();
            let mut pool = self.inner.pool.lock();
            let st = pool.health.entry(account_id.to_string()).or_default();
            let base = cooldown_base_secs.max(5);
            match kind {
                PoolErrorKind::RateLimited => {
                    let shift = st.consecutive_failures.saturating_sub(1).min(2);
                    let secs = (base * (1u64 << (shift * 2))).min(300);
                    st.cooldown_until = Some(now + Duration::from_secs(secs));
                }
                PoolErrorKind::DailyQuota => {
                    st.cooldown_until = Some(now + Duration::from_secs(3600));
                }
                PoolErrorKind::DownloadQuota => {
                    st.cooldown_until = Some(now + Duration::from_secs(base * 2));
                }
                PoolErrorKind::AuthDead => {
                    st.dead_reason = Some(raw_err.chars().take(180).collect());
                }
                PoolErrorKind::DriveDenied => {
                    if !drive_id.is_empty() {
                        st.read_denied_drives.retain(|_, until| *until > now);
                        st.read_denied_drives
                            .insert(drive_id.to_string(), now + denial_ttl);
                    }
                }
                PoolErrorKind::WriteDenied => {
                    if !drive_id.is_empty() {
                        st.write_denied_drives.retain(|_, until| *until > now);
                        st.write_denied_drives
                            .insert(drive_id.to_string(), now + denial_ttl);
                    }
                }
                PoolErrorKind::Transient => {
                    if st.consecutive_failures >= 3 {
                        st.cooldown_until = Some(now + Duration::from_secs(30));
                    }
                }
                PoolErrorKind::Fatal => {}
            }
        }
        if kind == PoolErrorKind::AuthDead {
            self.inner.tokens.write().remove(account_id);
        }
    }

    pub(in crate::gdrive) fn clear_drive_denial(
        &self,
        account_id: &str,
        drive_id: &str,
        clear_write: bool,
    ) {
        if drive_id.is_empty() {
            return;
        }
        let mut pool = self.inner.pool.lock();
        if let Some(st) = pool.health.get_mut(account_id) {
            st.read_denied_drives.remove(drive_id);
            if clear_write {
                st.write_denied_drives.remove(drive_id);
            }
        }
    }

    fn select_candidate_index_locked(
        pool: &mut PoolState,
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        candidates: &[GoogleAccount],
        drive_id: &str,
        exclude_ids: &HashSet<String>,
        require_write: bool,
    ) -> Option<usize> {
        let now = Instant::now();

        let eligible: Vec<usize> = candidates
            .iter()
            .enumerate()
            .filter(|(_, a)| a.enabled && (!require_write || !a.read_only_lock))
            .filter(|(_, a)| !exclude_ids.contains(&a.id))
            .filter(|(_, a)| {
                let st = pool.health.get(&a.id);
                let is_dead = st.and_then(|s| s.dead_reason.as_ref()).is_some();
                let is_read_denied = !drive_id.is_empty()
                    && st
                        .and_then(|s| s.read_denied_drives.get(drive_id))
                        .is_some_and(|&until| until > now);
                let is_write_denied = require_write
                    && !drive_id.is_empty()
                    && st
                        .and_then(|s| s.write_denied_drives.get(drive_id))
                        .is_some_and(|&until| until > now);
                !is_dead && !is_read_denied && !is_write_denied
            })
            .map(|(idx, _)| idx)
            .collect();

        if eligible.is_empty() {
            return None;
        }

        let healthy: Vec<usize> = eligible
            .iter()
            .copied()
            .filter(|&idx| {
                pool.health
                    .get(&candidates[idx].id)
                    .and_then(|s| s.cooldown_until)
                    .map(|u| u <= now)
                    .unwrap_or(true)
            })
            .collect();

        if healthy.is_empty() {
            // All eligible accounts are temporarily cooling: pick the one whose cooldown expires soonest
            return eligible.into_iter().min_by_key(|&idx| {
                pool.health
                    .get(&candidates[idx].id)
                    .and_then(|s| s.cooldown_until)
                    .unwrap_or(now)
            });
        }

        let chosen_idx = match strategy {
            PoolScheduleStrategy::Failover => healthy[0],
            PoolScheduleStrategy::RoundRobin => {
                let cursor = pool.rr_cursors.entry(pool_key.to_string()).or_insert(0);
                let pos = *cursor % healthy.len();
                *cursor = (*cursor + 1) % healthy.len();
                healthy[pos]
            }
            PoolScheduleStrategy::LeastInflight => {
                let cursor = pool.rr_cursors.entry(pool_key.to_string()).or_insert(0);
                let start_off = *cursor % healthy.len();
                *cursor = (*cursor + 1) % healthy.len();
                let mut best_idx = healthy[start_off];
                let mut best_score = (usize::MAX, u64::MAX);
                for i in 0..healthy.len() {
                    let idx = healthy[(start_off + i) % healthy.len()];
                    let st = pool.health.get(&candidates[idx].id);
                    let inflight = st.map(|s| s.inflight).unwrap_or(0);
                    let lat = st.map(|s| s.avg_latency_ms as u64).unwrap_or(0);
                    let score = (inflight, lat);
                    if score < best_score {
                        best_score = score;
                        best_idx = idx;
                    }
                }
                best_idx
            }
        };

        Some(chosen_idx)
    }

    /// Selects the best healthy account from `candidates` using the pool's scheduling strategy.
    /// Falls back to the earliest-cooling non-dead account if all candidates are temporarily cooling.
    pub fn select_from_pool(
        &self,
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        candidates: &[GoogleAccount],
        drive_id: &str,
        exclude_ids: &HashSet<String>,
        require_write: bool,
    ) -> Option<GoogleAccount> {
        let idx = {
            let mut pool = self.inner.pool.lock();
            Self::select_candidate_index_locked(
                &mut pool,
                pool_key,
                strategy,
                candidates,
                drive_id,
                exclude_ids,
                require_write,
            )
        }?;
        Some(candidates[idx].clone())
    }

    /// Selects the best candidate index and increments its `inflight` counter in one lock
    /// acquisition without cloning `GoogleAccount` inside the critical section.
    pub(in crate::gdrive) fn select_and_begin_from_pool(
        &self,
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        candidates: &[GoogleAccount],
        drive_id: &str,
        exclude_ids: &HashSet<String>,
        require_write: bool,
    ) -> Option<(usize, AccountCallGuard)> {
        let idx = {
            let mut pool = self.inner.pool.lock();
            let idx = Self::select_candidate_index_locked(
                &mut pool,
                pool_key,
                strategy,
                candidates,
                drive_id,
                exclude_ids,
                require_write,
            )?;
            let st = pool.health.entry(candidates[idx].id.clone()).or_default();
            st.inflight += 1;
            idx
        };
        let guard = AccountCallGuard {
            pool: self.inner.pool.clone(),
            account_id: candidates[idx].id.clone(),
            started_at: Instant::now(),
            completed: false,
        };
        Some((idx, guard))
    }

    pub(in crate::gdrive) async fn execute_pooled<T, F, Fut>(
        &self,
        candidates: &[GoogleAccount],
        opts: PooledCallOptions<'_>,
        mut op: F,
    ) -> Result<T>
    where
        F: FnMut(GoogleAccount) -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        let mut tried = HashSet::new();
        let mut download_quota_hits = 0usize;
        let mut write_not_found_hits = 0usize;
        let max_attempts = candidates.len().clamp(1, opts.max_attempt_cap.max(1));
        let mut last_err = anyhow!("{}", opts.empty_pool_msg);

        for _ in 0..max_attempts {
            let Some((idx, guard)) = self.select_and_begin_from_pool(
                opts.pool_key,
                opts.strategy,
                candidates,
                opts.drive_id,
                &tried,
                opts.require_writable,
            ) else {
                break;
            };
            let acc_id = &candidates[idx].id;
            tried.insert(acc_id.clone());
            match op(candidates[idx].clone()).await {
                Ok(val) => {
                    guard.mark_success();
                    self.clear_drive_denial(acc_id, opts.drive_id, opts.require_writable);
                    return Ok(val);
                }
                Err(e) => {
                    let msg = format!("{:#}", e);
                    let kind = Self::classify_error_for_op(&msg, opts.require_writable);
                    guard.mark_error();
                    let error_drive_id = if opts.record_drive_denied {
                        opts.drive_id
                    } else {
                        ""
                    };
                    self.record_pool_error(
                        acc_id,
                        error_drive_id,
                        kind,
                        opts.cooldown_base_secs,
                        &msg,
                    );
                    last_err = e;
                    if let Some(file_id) = opts.download_quota_file_id {
                        if kind == PoolErrorKind::DownloadQuota {
                            download_quota_hits += 1;
                            if download_quota_hits >= 2 {
                                bail!(
                                    "文件 {} 触发单文件下载配额限制（已由 2 个账号确认）: {}",
                                    file_id,
                                    msg
                                );
                            }
                            continue;
                        }
                    }
                    if opts.require_writable
                        && kind == PoolErrorKind::Fatal
                        && Self::is_not_found_error(&msg)
                    {
                        write_not_found_hits += 1;
                        if write_not_found_hits < 2 {
                            continue;
                        }
                        return Err(last_err);
                    }
                    if kind == PoolErrorKind::Fatal {
                        return Err(last_err);
                    }
                }
            }
        }
        Err(last_err)
    }

    pub async fn download_file_bytes_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        file_id: &str,
    ) -> Result<Vec<u8>> {
        self.execute_pooled(
            candidates,
            PooledCallOptions {
                pool_key,
                strategy,
                cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "号池内无可用账号",
                download_quota_file_id: Some(file_id),
            },
            |acc| async move { self.download_file_bytes(&acc, file_id).await },
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn download_file_to_path_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        file_id: &str,
        target: &Path,
    ) -> Result<u64> {
        self.execute_pooled(
            candidates,
            PooledCallOptions {
                pool_key,
                strategy,
                cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "号池内无可用账号",
                download_quota_file_id: Some(file_id),
            },
            |acc| async move { self.download_file_to_path(&acc, file_id, target).await },
        )
        .await
    }

    pub async fn download_file_stream_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        file_id: &str,
    ) -> Result<reqwest::Response> {
        self.download_file_stream_pooled_range(
            candidates,
            pool_key,
            strategy,
            cooldown_base_secs,
            drive_id,
            file_id,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn download_file_stream_pooled_range(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        file_id: &str,
        range_header: Option<&str>,
    ) -> Result<reqwest::Response> {
        self.execute_pooled(
            candidates,
            PooledCallOptions {
                pool_key,
                strategy,
                cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "号池内无可用账号",
                download_quota_file_id: Some(file_id),
            },
            |acc| async move {
                self.download_file_stream_with_range_header(&acc, file_id, range_header)
                    .await
            },
        )
        .await
    }

    pub async fn list_live_folder_children_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        is_team_drive: bool,
        folder_id: &str,
    ) -> Result<Vec<CloudNode>> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 4,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "号池内无可用账号",
                download_quota_file_id: None,
            },
            |acc| async move {
                self.list_live_folder_children(&acc, drive_id, is_team_drive, folder_id)
                    .await
            },
        )
        .await
    }

    pub async fn has_any_live_child_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        is_team_drive: bool,
        folder_id: &str,
    ) -> Result<bool> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 4,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "号池内无可用账号",
                download_quota_file_id: None,
            },
            |acc| async move {
                self.has_any_live_child(&acc, drive_id, is_team_drive, folder_id)
                    .await
            },
        )
        .await
    }

    pub async fn trash_file_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        file_id: &str,
    ) -> Result<()> {
        self.execute_pooled(
            candidates,
            PooledCallOptions {
                pool_key,
                strategy,
                cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "无可用可写账号执行回收操作",
                download_quota_file_id: None,
            },
            |acc| async move { self.trash_file(&acc, file_id).await },
        )
        .await
    }

    pub async fn rename_file_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        file_id: &str,
        new_name: &str,
    ) -> Result<()> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "无可用可写账号执行改名操作",
                download_quota_file_id: None,
            },
            |acc| async move { self.rename_file(&acc, file_id, new_name).await },
        )
        .await
    }

    pub async fn move_file_parent_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        file_id: &str,
        old_parent_id: &str,
        new_parent_id: &str,
    ) -> Result<()> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "无可用可写账号执行移动操作",
                download_quota_file_id: None,
            },
            |acc| async move {
                self.move_file_parent(&acc, file_id, old_parent_id, new_parent_id)
                    .await
            },
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn upload_metadata_file_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        parent_id: &str,
        existing_file_id: Option<&str>,
        file_name: &str,
        bytes: &[u8],
    ) -> Result<CloudNode> {
        self.execute_pooled(
            candidates,
            PooledCallOptions {
                pool_key,
                strategy,
                cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "无可用可写账号执行元数据上传",
                download_quota_file_id: None,
            },
            |acc| async move {
                self.upload_metadata_file(
                    &acc,
                    drive_id,
                    parent_id,
                    existing_file_id,
                    file_name,
                    bytes,
                )
                .await
            },
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn upload_file_resumable_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        parent_id: &str,
        existing_file_id: Option<&str>,
        file_name: &str,
        source_path: &Path,
    ) -> Result<CloudNode> {
        self.execute_pooled(
            candidates,
            PooledCallOptions {
                pool_key,
                strategy,
                cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "无可用可写账号执行文件上传",
                download_quota_file_id: None,
            },
            |acc| async move {
                self.upload_file_resumable(
                    &acc,
                    drive_id,
                    parent_id,
                    existing_file_id,
                    file_name,
                    source_path,
                )
                .await
            },
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_folder_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        parent_id: &str,
        name: &str,
    ) -> Result<CloudNode> {
        self.execute_pooled(
            candidates,
            PooledCallOptions {
                pool_key,
                strategy,
                cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "无可用可写账号执行目录创建操作",
                download_quota_file_id: None,
            },
            |acc| async move { self.create_folder(&acc, drive_id, parent_id, name).await },
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn copy_file_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        file_id: &str,
        dst_parent_id: &str,
        new_name: Option<&str>,
    ) -> Result<CloudNode> {
        self.execute_pooled(
            candidates,
            PooledCallOptions {
                pool_key,
                strategy,
                cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                // Do not permanently poison dst_drive denied_drives on 403/404 from files.copy,
                // since those errors may reflect missing/unreadable source files or source drives.
                record_drive_denied: false,
                empty_pool_msg: "无可用可写账号执行文件复制操作",
                download_quota_file_id: None,
            },
            |acc| async move {
                self.copy_file(&acc, drive_id, file_id, dst_parent_id, new_name)
                    .await
            },
        )
        .await
    }
}
