pub mod binary;
pub mod docker;

use crate::models::AppConfig;
use crate::outbound::{build_redirect_policy, OutboundPolicy, ValidatingDnsResolver};
use anyhow::{anyhow, bail, Context, Result};
use chrono::{DateTime, Utc};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

pub const DEFAULT_GITHUB_REPO: &str = "RingoPipe/strmflow";
const DEFAULT_GITHUB_API_BASE: &str = "https://api.github.com";
const DEFAULT_RESTART_LEASE: Duration = Duration::from_secs(120);
const DEFAULT_HELPER_POLL_INTERVAL: Duration = Duration::from_secs(2);
const BINARY_DOWNLOAD_TOTAL_TIMEOUT: Duration = Duration::from_secs(600);

pub fn process_boot_id() -> &'static str {
    static BOOT_ID: OnceLock<String> = OnceLock::new();
    BOOT_ID.get_or_init(|| uuid::Uuid::new_v4().to_string())
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn current_build_commit() -> &'static str {
    option_env!("STRMFLOW_BUILD_COMMIT").unwrap_or("unknown")
}

pub fn current_build_channel() -> &'static str {
    option_env!("STRMFLOW_BUILD_CHANNEL").unwrap_or("stable")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateCapability {
    DockerSocket,
    WatchtowerApi,
    DockerManual,
    NativeBinary,
}

impl UpdateCapability {
    /// Maps this capability to its bounded Prometheus `capability` label value.
    pub const fn as_metric_label(self) -> &'static str {
        match self {
            Self::DockerSocket => "docker_socket",
            Self::WatchtowerApi => "watchtower_api",
            Self::DockerManual => "docker_manual",
            Self::NativeBinary => "native_binary",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCheckInfo {
    pub channel: String,
    pub latest_version: String,
    pub latest_commit: Option<String>,
    pub has_update: bool,
    pub published_at: Option<String>,
    pub release_url: String,
    pub release_notes: String,
    pub binary_asset_name: Option<String>,
    pub binary_asset_url: Option<String>,
    pub checksums_url: Option<String>,
    pub checked_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateStatusSnapshot {
    pub boot_id: String,
    pub current_version: String,
    pub current_commit: String,
    pub current_channel: String,
    pub effective_channel: String,
    pub capability: UpdateCapability,
    pub can_self_update: bool,
    pub in_docker: bool,
    pub container_image: Option<String>,
    pub target_image: Option<String>,
    pub compose_drift_warning: Option<String>,
    pub pinned_tag_warning: Option<String>,
    pub manual_command: Option<String>,
    pub applying: bool,
    pub last_error: Option<String>,
    pub latest: Option<UpdateCheckInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateApplyResult {
    pub started: bool,
    pub will_restart: bool,
    pub capability: UpdateCapability,
    pub target_version: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ApplyLockState {
    Idle,
    InFlight,
    RestartPending { expires_at: Instant },
}

struct ApplyFailure {
    capability: UpdateCapability,
    outcome: &'static str,
    err: anyhow::Error,
}

struct ApplyGuard<'a> {
    state: &'a Mutex<ApplyLockState>,
    armed: bool,
}

impl ApplyGuard<'_> {
    fn enter_restart_pending(mut self, now: Instant, lease: Duration) -> Instant {
        let expires_at = now + lease;
        let mut state = self.state.lock();
        *state = ApplyLockState::RestartPending { expires_at };
        self.armed = false;
        expires_at
    }
}

impl Drop for ApplyGuard<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut state = self.state.lock();
        if *state == ApplyLockState::InFlight {
            *state = ApplyLockState::Idle;
        }
    }
}

pub struct UpdateManager {
    github_api_base: String,
    github_repo: String,
    docker_socket_path: String,
    cached_checks: RwLock<HashMap<String, UpdateCheckInfo>>,
    last_error: Arc<RwLock<Option<String>>>,
    last_notified_key: RwLock<Option<String>>,
    apply_state: Arc<Mutex<ApplyLockState>>,
    restart_lease: Duration,
    helper_poll_interval: Duration,
    shutdown_rx: RwLock<Option<tokio::sync::watch::Receiver<bool>>>,
    #[cfg(test)]
    test_in_docker: Option<bool>,
    #[cfg(test)]
    test_docker_runtime: Option<Option<docker::DockerRuntimeInfo>>,
    #[cfg(test)]
    test_native_apply_result: Option<String>,
    #[cfg(test)]
    test_clock_offset: Arc<Mutex<Duration>>,
}

impl Default for UpdateManager {
    fn default() -> Self {
        Self::new()
    }
}

impl UpdateManager {
    pub fn new() -> Self {
        let github_repo = std::env::var("STRMFLOW_UPDATE_REPO")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_GITHUB_REPO.to_string());
        let docker_socket_path = std::env::var("STRMFLOW_DOCKER_SOCKET")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| docker::DEFAULT_DOCKER_SOCKET_PATH.to_string());
        Self {
            github_api_base: DEFAULT_GITHUB_API_BASE.to_string(),
            github_repo,
            docker_socket_path,
            cached_checks: RwLock::new(HashMap::new()),
            last_error: Arc::new(RwLock::new(None)),
            last_notified_key: RwLock::new(None),
            apply_state: Arc::new(Mutex::new(ApplyLockState::Idle)),
            restart_lease: DEFAULT_RESTART_LEASE,
            helper_poll_interval: DEFAULT_HELPER_POLL_INTERVAL,
            shutdown_rx: RwLock::new(None),
            #[cfg(test)]
            test_in_docker: None,
            #[cfg(test)]
            test_docker_runtime: None,
            #[cfg(test)]
            test_native_apply_result: None,
            #[cfg(test)]
            test_clock_offset: Arc::new(Mutex::new(Duration::ZERO)),
        }
    }

    pub fn with_shutdown_rx(self, shutdown_rx: tokio::sync::watch::Receiver<bool>) -> Self {
        *self.shutdown_rx.write() = Some(shutdown_rx);
        self
    }

    pub fn set_shutdown_rx(&self, shutdown_rx: tokio::sync::watch::Receiver<bool>) {
        *self.shutdown_rx.write() = Some(shutdown_rx);
    }

    fn current_shutdown_rx(&self) -> Option<tokio::sync::watch::Receiver<bool>> {
        self.shutdown_rx.read().clone()
    }

    #[cfg(any(test, debug_assertions))]
    pub fn with_github_api_base(mut self, base: impl Into<String>) -> Self {
        self.github_api_base = base.into();
        self
    }

    #[cfg(test)]
    pub(crate) fn with_restart_lease(mut self, lease: Duration) -> Self {
        self.restart_lease = lease;
        self
    }

    #[cfg(test)]
    pub(crate) fn with_in_docker_override(mut self, in_docker: bool) -> Self {
        self.test_in_docker = Some(in_docker);
        self
    }

    #[cfg(test)]
    pub(crate) fn with_docker_runtime_override(
        mut self,
        runtime: Option<docker::DockerRuntimeInfo>,
    ) -> Self {
        self.test_docker_runtime = Some(runtime);
        self
    }

    #[cfg(test)]
    pub(crate) fn with_native_apply_result(mut self, msg: impl Into<String>) -> Self {
        self.test_native_apply_result = Some(msg.into());
        self
    }

    #[cfg(test)]
    pub(crate) fn with_docker_socket_path(mut self, path: impl Into<String>) -> Self {
        self.docker_socket_path = path.into();
        self
    }

    #[cfg(all(unix, test))]
    pub(crate) fn with_helper_poll_interval(mut self, interval: Duration) -> Self {
        self.helper_poll_interval = interval;
        self
    }

    #[cfg(test)]
    pub(crate) fn advance_test_clock(&self, delta: Duration) {
        let mut offset = self.test_clock_offset.lock();
        *offset += delta;
    }

    fn now(&self) -> Instant {
        #[cfg(test)]
        {
            Self::now_with_offset(&self.test_clock_offset)
        }
        #[cfg(not(test))]
        {
            Instant::now()
        }
    }

    #[cfg(test)]
    fn now_with_offset(test_clock_offset: &Mutex<Duration>) -> Instant {
        let offset = *test_clock_offset.lock();
        let base = Instant::now();
        if offset.is_zero() {
            base
        } else {
            base.checked_add(offset).unwrap_or(base)
        }
    }

    fn expire_stale_restart_lease(state: &mut ApplyLockState, now: Instant) -> bool {
        if let ApplyLockState::RestartPending { expires_at } = *state {
            if now >= expires_at {
                *state = ApplyLockState::Idle;
                return true;
            }
        }
        false
    }

    fn try_acquire_apply_guard(&self) -> Option<ApplyGuard<'_>> {
        let expired = {
            let mut state = self.apply_state.lock();
            let expired = Self::expire_stale_restart_lease(&mut state, self.now());
            if *state != ApplyLockState::Idle {
                return None;
            }
            *state = ApplyLockState::InFlight;
            expired
        };
        if expired {
            crate::metrics::record_updater_restart_lease_expiration();
            tracing::warn!(
                component = "updater",
                "Previous update restart lease expired without process exit; releasing update lock"
            );
        }
        Some(ApplyGuard {
            state: &self.apply_state,
            armed: true,
        })
    }

    fn spawn_helper_exit_monitor(&self, helper_id: String, expires_at: Instant) {
        let apply_state = Arc::clone(&self.apply_state);
        let last_error = Arc::clone(&self.last_error);
        let socket_path = self.docker_socket_path.clone();
        let poll_interval = self.helper_poll_interval.max(Duration::from_millis(10));
        #[cfg(test)]
        let test_clock_offset = Arc::clone(&self.test_clock_offset);
        let mut shutdown_rx = self.current_shutdown_rx();

        tokio::spawn(async move {
            let before_expiry = || {
                #[cfg(test)]
                {
                    Self::now_with_offset(&test_clock_offset) < expires_at
                }
                #[cfg(not(test))]
                {
                    Instant::now() < expires_at
                }
            };
            while before_expiry() {
                if shutdown_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
                    return;
                }
                if let Some(rx) = shutdown_rx.as_mut() {
                    tokio::select! {
                        biased;
                        res = rx.changed() => {
                            if res.is_err() || *rx.borrow() {
                                return;
                            }
                            continue;
                        }
                        _ = tokio::time::sleep(poll_interval) => {}
                    }
                } else {
                    tokio::time::sleep(poll_interval).await;
                }
                if *apply_state.lock() != (ApplyLockState::RestartPending { expires_at }) {
                    return;
                }
                if let Some(exit_code) =
                    docker::inspect_helper_container_exited(&socket_path, &helper_id).await
                {
                    let cleared = {
                        let mut state = apply_state.lock();
                        if *state == (ApplyLockState::RestartPending { expires_at }) {
                            *state = ApplyLockState::Idle;
                            true
                        } else {
                            false
                        }
                    };
                    if cleared {
                        tracing::warn!(
                            helper_id = %helper_id,
                            exit_code = ?exit_code,
                            "Docker self-update helper exited while container stayed running; releasing update lock"
                        );
                        if let Some(code) = exit_code.filter(|&c| c != 0) {
                            *last_error.write() = Some(format!(
                                "自更新辅助容器异常退出 (exit code {})，已自动解除更新锁定",
                                code
                            ));
                        }
                    }
                    return;
                }
            }
        });
    }

    #[cfg(test)]
    fn finish_apply(
        &self,
        guard: ApplyGuard<'_>,
        res: Result<UpdateApplyResult>,
    ) -> Result<UpdateApplyResult> {
        self.finish_apply_with_helper(guard, res, None)
    }

    #[cfg(test)]
    fn finish_apply_with_helper(
        &self,
        guard: ApplyGuard<'_>,
        res: Result<UpdateApplyResult>,
        helper_id: Option<String>,
    ) -> Result<UpdateApplyResult> {
        let mapped = res.map_err(|err| ApplyFailure {
            capability: UpdateCapability::NativeBinary,
            outcome: "error",
            err,
        });
        self.finish_apply_with_helper_timed(guard, mapped, helper_id, Instant::now())
    }

    fn finish_apply_with_helper_timed(
        &self,
        guard: ApplyGuard<'_>,
        res: std::result::Result<UpdateApplyResult, ApplyFailure>,
        helper_id: Option<String>,
        started: Instant,
    ) -> Result<UpdateApplyResult> {
        let elapsed = started.elapsed();
        match res {
            Ok(ok) => {
                let outcome = if ok.started { "started" } else { "noop" };
                let capability_label = ok.capability.as_metric_label();
                crate::metrics::record_updater_apply(capability_label, outcome, elapsed);
                tracing::info!(
                    component = "updater",
                    capability = capability_label,
                    outcome = outcome,
                    target_version = %ok.target_version,
                    will_restart = ok.will_restart,
                    duration_ms = elapsed.as_millis() as u64,
                    "Self-update apply completed"
                );
                if ok.will_restart {
                    let expires_at = guard.enter_restart_pending(self.now(), self.restart_lease);
                    if let Some(hid) = helper_id {
                        self.spawn_helper_exit_monitor(hid, expires_at);
                    }
                } else {
                    drop(guard);
                }
                *self.last_error.write() = None;
                Ok(ok)
            }
            Err(failure) => {
                let capability_label = failure.capability.as_metric_label();
                crate::metrics::record_updater_apply(capability_label, failure.outcome, elapsed);
                tracing::warn!(
                    component = "updater",
                    capability = capability_label,
                    outcome = failure.outcome,
                    duration_ms = elapsed.as_millis() as u64,
                    error = %failure.err,
                    "Self-update apply did not start"
                );
                drop(guard);
                *self.last_error.write() = Some(failure.err.to_string());
                Err(failure.err)
            }
        }
    }

    pub fn is_applying(&self) -> bool {
        let (applying, expired) = {
            let mut state = self.apply_state.lock();
            let expired = Self::expire_stale_restart_lease(&mut state, self.now());
            (*state != ApplyLockState::Idle, expired)
        };
        if expired {
            crate::metrics::record_updater_restart_lease_expiration();
            tracing::warn!(
                component = "updater",
                "Previous update restart lease expired without process exit; releasing update lock"
            );
        }
        applying
    }

    async fn probe_docker_runtime(&self) -> Option<docker::DockerRuntimeInfo> {
        self.probe_docker_runtime_if_in_docker(true).await
    }

    async fn probe_docker_runtime_if_in_docker(
        &self,
        in_docker: bool,
    ) -> Option<docker::DockerRuntimeInfo> {
        #[cfg(test)]
        if let Some(ref override_runtime) = self.test_docker_runtime {
            return override_runtime.clone();
        }
        if in_docker {
            docker::probe_docker_runtime(&self.docker_socket_path).await
        } else {
            None
        }
    }

    fn is_running_in_docker(&self) -> bool {
        #[cfg(test)]
        if let Some(override_in_docker) = self.test_in_docker {
            return override_in_docker;
        }
        docker::is_running_in_docker()
    }

    async fn detect_capability(&self, cfg: &AppConfig) -> UpdateCapability {
        let in_docker = self.is_running_in_docker();
        let docker_runtime = self.probe_docker_runtime_if_in_docker(in_docker).await;
        if docker_runtime.is_some() {
            UpdateCapability::DockerSocket
        } else if in_docker {
            if !cfg.update.watchtower_url.trim().is_empty() {
                UpdateCapability::WatchtowerApi
            } else {
                UpdateCapability::DockerManual
            }
        } else {
            UpdateCapability::NativeBinary
        }
    }

    pub fn should_notify_for(&self, key: &str) -> bool {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return false;
        }
        let mut guard = self.last_notified_key.write();
        if guard.as_deref() == Some(trimmed) {
            return false;
        }
        *guard = Some(trimmed.to_string());
        true
    }

    pub async fn status_snapshot(
        &self,
        cfg: &AppConfig,
        override_channel: Option<&str>,
    ) -> UpdateStatusSnapshot {
        self.status_snapshot_with_docker_env(cfg, override_channel, self.is_running_in_docker())
            .await
    }

    pub(crate) async fn status_snapshot_with_docker_env(
        &self,
        cfg: &AppConfig,
        override_channel: Option<&str>,
        in_docker: bool,
    ) -> UpdateStatusSnapshot {
        let docker_runtime = self.probe_docker_runtime_if_in_docker(in_docker).await;
        let in_docker = docker_runtime.is_some() || in_docker;

        let runtime_channel = docker_runtime
            .as_ref()
            .and_then(|rt| infer_channel_from_image_tag(&rt.current_image))
            .unwrap_or_else(|| current_build_channel().to_string());

        let effective_channel = resolve_effective_channel(
            override_channel.unwrap_or(cfg.update.channel.as_str()),
            &runtime_channel,
        );

        let capability = if docker_runtime.is_some() {
            UpdateCapability::DockerSocket
        } else if in_docker {
            if !cfg.update.watchtower_url.trim().is_empty() {
                UpdateCapability::WatchtowerApi
            } else {
                UpdateCapability::DockerManual
            }
        } else {
            UpdateCapability::NativeBinary
        };

        let container_image = docker_runtime.as_ref().map(|r| r.current_image.clone());
        let target_image = container_image
            .as_deref()
            .map(|img| build_target_image_for_channel(img, &effective_channel));

        let compose_drift_warning = container_image
            .as_deref()
            .and_then(|img| compose_drift_warning_for_channel(img, &effective_channel));
        let pinned_tag_warning = container_image
            .as_deref()
            .and_then(|img| pinned_tag_warning_for_image(img, &effective_channel));

        let latest = self.cached_checks.read().get(&effective_channel).cloned();
        let can_self_update = match capability {
            UpdateCapability::DockerSocket | UpdateCapability::WatchtowerApi => true,
            UpdateCapability::DockerManual => false,
            UpdateCapability::NativeBinary => {
                effective_channel == "stable" && binary::current_release_asset_spec().is_some()
            }
        };

        let manual_command = if in_docker {
            let tag = if effective_channel == "dev" {
                "dev"
            } else {
                "latest"
            };
            Some(format!(
                "docker compose pull && docker compose up -d  # ghcr.io/ringopipe/strmflow:{}",
                tag
            ))
        } else {
            None
        };

        UpdateStatusSnapshot {
            boot_id: process_boot_id().to_string(),
            current_version: current_version().to_string(),
            current_commit: current_build_commit().to_string(),
            current_channel: runtime_channel,
            effective_channel,
            capability,
            can_self_update,
            in_docker,
            container_image,
            target_image,
            compose_drift_warning,
            pinned_tag_warning,
            manual_command,
            applying: self.is_applying(),
            last_error: self.last_error.read().clone(),
            latest,
        }
    }

    pub async fn check_for_updates(
        &self,
        cfg: &AppConfig,
        override_channel: Option<&str>,
    ) -> Result<UpdateStatusSnapshot> {
        let started = Instant::now();
        let base_snap = self.status_snapshot(cfg, override_channel).await;
        let channel = crate::metrics::updater_channel_label(&base_snap.effective_channel);
        let policy = OutboundPolicy::from_config_and_env(
            cfg.server.block_private_outbound,
            &cfg.server.outbound_allowlist,
        );
        let client = match build_github_client_with_policy(cfg, policy.clone()) {
            Ok(client) => client,
            Err(err) => {
                let elapsed = started.elapsed();
                crate::metrics::record_updater_check(channel, "error", elapsed);
                tracing::warn!(
                    component = "updater",
                    channel = channel,
                    outcome = "error",
                    duration_ms = elapsed.as_millis() as u64,
                    error = %err,
                    "Self-update check failed while building HTTP client"
                );
                return Err(err);
            }
        };
        let check_res = if base_snap.effective_channel == "dev" {
            self.fetch_latest_dev(&client, &policy).await
        } else {
            self.fetch_latest_stable(&client, &policy).await
        };

        let elapsed = started.elapsed();
        match check_res {
            Ok(info) => {
                let outcome = if info.has_update {
                    "update_available"
                } else {
                    "up_to_date"
                };
                crate::metrics::record_updater_check(channel, outcome, elapsed);
                tracing::info!(
                    component = "updater",
                    channel = channel,
                    outcome = outcome,
                    latest_version = %info.latest_version,
                    has_update = info.has_update,
                    duration_ms = elapsed.as_millis() as u64,
                    "Self-update check completed"
                );
                self.cached_checks
                    .write()
                    .insert(base_snap.effective_channel.clone(), info);
                *self.last_error.write() = None;
                Ok(self.status_snapshot(cfg, override_channel).await)
            }
            Err(err) => {
                crate::metrics::record_updater_check(channel, "error", elapsed);
                tracing::warn!(
                    component = "updater",
                    channel = channel,
                    outcome = "error",
                    duration_ms = elapsed.as_millis() as u64,
                    error = %err,
                    "Self-update check failed"
                );
                *self.last_error.write() = Some(err.to_string());
                Err(err)
            }
        }
    }

    pub async fn apply_update<F>(
        &self,
        cfg: &AppConfig,
        override_channel: Option<&str>,
        allow_channel_switch: bool,
        force_while_busy: bool,
        has_active_jobs: bool,
        request_shutdown: F,
    ) -> Result<UpdateApplyResult>
    where
        F: FnOnce() + Send + 'static,
    {
        let started = Instant::now();
        if has_active_jobs && !force_while_busy {
            let capability = self.detect_capability(cfg).await;
            let elapsed = started.elapsed();
            let capability_label = capability.as_metric_label();
            crate::metrics::record_updater_apply(capability_label, "rejected", elapsed);
            tracing::warn!(
                component = "updater",
                capability = capability_label,
                outcome = "rejected",
                reason = "active_jobs",
                duration_ms = elapsed.as_millis() as u64,
                "Self-update apply rejected while background jobs are active"
            );
            bail!("当前有正在运行的同步、拉树或工作流任务，请等待空闲后再更新");
        }
        let Some(guard) = self.try_acquire_apply_guard() else {
            let capability = self.detect_capability(cfg).await;
            let elapsed = started.elapsed();
            let capability_label = capability.as_metric_label();
            crate::metrics::record_updater_apply(capability_label, "rejected", elapsed);
            tracing::warn!(
                component = "updater",
                capability = capability_label,
                outcome = "rejected",
                reason = "already_applying",
                duration_ms = elapsed.as_millis() as u64,
                "Self-update apply rejected because another update is already in progress"
            );
            bail!("已有更新任务正在执行中，请勿重复触发");
        };

        let res = self
            .apply_update_inner(
                cfg,
                override_channel,
                allow_channel_switch,
                request_shutdown,
            )
            .await;

        match res {
            Ok((ok, helper_id)) => {
                self.finish_apply_with_helper_timed(guard, Ok(ok), helper_id, started)
            }
            Err(failure) => self.finish_apply_with_helper_timed(guard, Err(failure), None, started),
        }
    }

    async fn apply_update_inner<F>(
        &self,
        cfg: &AppConfig,
        override_channel: Option<&str>,
        allow_channel_switch: bool,
        request_shutdown: F,
    ) -> std::result::Result<(UpdateApplyResult, Option<String>), ApplyFailure>
    where
        F: FnOnce() + Send + 'static,
    {
        let snap = match self.check_for_updates(cfg, override_channel).await {
            Ok(snap) => snap,
            Err(err) => {
                let capability = self.detect_capability(cfg).await;
                return Err(ApplyFailure {
                    capability,
                    outcome: "error",
                    err,
                });
            }
        };
        let capability = snap.capability;
        let fail_error = |err: anyhow::Error| ApplyFailure {
            capability,
            outcome: "error",
            err,
        };
        let fail_rejected = |err: anyhow::Error| ApplyFailure {
            capability,
            outcome: "rejected",
            err,
        };

        let latest = snap
            .latest
            .clone()
            .ok_or_else(|| fail_error(anyhow!("未能获取到最新版本信息")))?;

        if snap.compose_drift_warning.is_some() && !allow_channel_switch {
            return Err(fail_rejected(anyhow!(
                "{}",
                snap.compose_drift_warning
                    .as_deref()
                    .unwrap_or("跨通道更新需显式确认")
            )));
        }

        match capability {
            UpdateCapability::DockerSocket => {
                let runtime = self
                    .probe_docker_runtime()
                    .await
                    .ok_or_else(|| fail_error(anyhow!("Docker Socket 不可用，请检查挂载权限")))?;
                let target_image = snap
                    .target_image
                    .clone()
                    .unwrap_or_else(|| runtime.current_image.clone());
                let (outcome, helper_id) =
                    docker::trigger_docker_socket_self_update_tracked_with_cancel(
                        &self.docker_socket_path,
                        &runtime,
                        &target_image,
                        self.current_shutdown_rx(),
                    )
                    .await
                    .map_err(fail_error)?;
                Ok((
                    build_docker_socket_apply_result(
                        outcome,
                        latest.latest_version,
                        latest.has_update,
                        &target_image,
                    ),
                    helper_id,
                ))
            }
            UpdateCapability::WatchtowerApi => {
                let msg = trigger_watchtower_update(cfg).await.map_err(fail_error)?;
                Ok((
                    UpdateApplyResult {
                        started: true,
                        will_restart: true,
                        capability: UpdateCapability::WatchtowerApi,
                        target_version: latest.latest_version,
                        message: msg,
                    },
                    None,
                ))
            }
            UpdateCapability::DockerManual => Err(fail_rejected(anyhow!(
                "当前 Docker 容器未挂载 /var/run/docker.sock 且未配置 Watchtower API，请在宿主机执行 docker compose pull && docker compose up -d 完成更新"
            ))),
            UpdateCapability::NativeBinary => {
                if snap.effective_channel != "stable" {
                    return Err(fail_rejected(anyhow!(
                        "原生二进制部署仅支持稳定版 (stable) 自动下载更新；测试版请使用 Docker :dev 镜像"
                    )));
                }
                if !latest.has_update {
                    return Ok((
                        UpdateApplyResult {
                            started: false,
                            will_restart: false,
                            capability: UpdateCapability::NativeBinary,
                            target_version: latest.latest_version,
                            message: format!("当前已是最新版本 v{}", current_version()),
                        },
                        None,
                    ));
                }
                let (_, binary_name) = binary::current_release_asset_spec().ok_or_else(|| {
                    fail_error(anyhow!("当前操作系统/架构暂未提供官方预编译二进制包"))
                })?;
                let asset_name = latest
                    .binary_asset_name
                    .as_deref()
                    .ok_or_else(|| fail_error(anyhow!("该 Release 未包含适配当前平台的安装包")))?;
                let asset_url = latest
                    .binary_asset_url
                    .as_deref()
                    .ok_or_else(|| fail_error(anyhow!("缺少二进制安装包下载地址")))?;
                let checksums_url = latest.checksums_url.as_deref().ok_or_else(|| {
                    fail_error(anyhow!("缺少 SHA256SUMS.txt 校验文件，为安全起见已拒绝更新"))
                })?;

                let policy = OutboundPolicy::from_config_and_env(
                    cfg.server.block_private_outbound,
                    &cfg.server.outbound_allowlist,
                );
                let client =
                    build_binary_download_client_with_policy(cfg, policy.clone()).map_err(fail_error)?;
                let shutdown_rx = self.current_shutdown_rx();
                let msg = {
                    #[cfg(test)]
                    if let Some(ref stub_msg) = self.test_native_apply_result {
                        stub_msg.clone()
                    } else {
                        binary::apply_native_binary_update_with_cancel(
                            &client,
                            &policy,
                            binary::BinaryUpdateSpec {
                                asset_name,
                                asset_url,
                                checksums_url,
                                binary_name,
                            },
                            shutdown_rx,
                        )
                        .await
                        .map_err(fail_error)?
                    }
                    #[cfg(not(test))]
                    {
                        binary::apply_native_binary_update_with_cancel(
                            &client,
                            &policy,
                            binary::BinaryUpdateSpec {
                                asset_name,
                                asset_url,
                                checksums_url,
                                binary_name,
                            },
                            shutdown_rx,
                        )
                        .await
                        .map_err(fail_error)?
                    }
                };

                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(800)).await;
                    request_shutdown();
                });

                Ok((
                    UpdateApplyResult {
                        started: true,
                        will_restart: true,
                        capability: UpdateCapability::NativeBinary,
                        target_version: latest.latest_version,
                        message: msg,
                    },
                    None,
                ))
            }
        }
    }

    async fn fetch_latest_stable(
        &self,
        client: &reqwest::Client,
        policy: &OutboundPolicy,
    ) -> Result<UpdateCheckInfo> {
        let url = format!(
            "{}/repos/{}/releases/latest",
            self.github_api_base.trim_end_matches('/'),
            self.github_repo
        );
        let validated_url = policy
            .validate_url(&url)
            .map_err(|e| anyhow!("请求 GitHub Releases 接口失败: {}", e))?;
        let resp = client
            .get(validated_url)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| format_request_error("请求 GitHub Releases 接口失败", e))?;
        if !resp.status().is_success() {
            bail!(
                "GitHub Releases 返回异常状态 HTTP {}",
                resp.status().as_u16()
            );
        }
        let body: Value = resp.json().await.context("解析 GitHub Release JSON 失败")?;
        let tag = body
            .get("tag_name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if tag.is_empty() {
            bail!("GitHub Release 响应缺少 tag_name");
        }
        let published_at = body
            .get("published_at")
            .and_then(Value::as_str)
            .map(str::to_string);
        let release_url = body
            .get("html_url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let release_notes = body
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();

        let expected_suffixes = binary::current_release_asset_spec().map(|(s, _)| s);
        let mut binary_asset_name = None;
        let mut binary_asset_url = None;
        let mut binary_match_rank: Option<usize> = None;
        let mut checksums_url = None;
        if let Some(assets) = body.get("assets").and_then(Value::as_array) {
            for a in assets {
                let name = a.get("name").and_then(Value::as_str).unwrap_or("");
                let dl = a
                    .get("browser_download_url")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if name == "SHA256SUMS.txt" && !dl.is_empty() {
                    checksums_url = Some(dl.to_string());
                }
                if let Some(suffixes) = expected_suffixes {
                    if !dl.is_empty() {
                        if let Some(rank) =
                            suffixes.iter().position(|suffix| name.ends_with(suffix))
                        {
                            if binary_match_rank.is_none_or(|best| rank < best) {
                                binary_match_rank = Some(rank);
                                binary_asset_name = Some(name.to_string());
                                binary_asset_url = Some(dl.to_string());
                            }
                        }
                    }
                }
            }
        }

        let has_update = is_newer_semver(&tag, current_version());
        Ok(UpdateCheckInfo {
            channel: "stable".to_string(),
            latest_version: tag,
            latest_commit: None,
            has_update,
            published_at,
            release_url,
            release_notes,
            binary_asset_name,
            binary_asset_url,
            checksums_url,
            checked_at: Utc::now(),
        })
    }

    async fn fetch_latest_dev(
        &self,
        client: &reqwest::Client,
        policy: &OutboundPolicy,
    ) -> Result<UpdateCheckInfo> {
        let url = format!(
            "{}/repos/{}/commits/dev",
            self.github_api_base.trim_end_matches('/'),
            self.github_repo
        );
        let validated_url = policy
            .validate_url(&url)
            .map_err(|e| anyhow!("请求 GitHub dev 分支提交失败: {}", e))?;
        let resp = client
            .get(validated_url)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| format_request_error("请求 GitHub dev 分支提交失败", e))?;
        if !resp.status().is_success() {
            bail!(
                "GitHub dev 提交查询返回异常状态 HTTP {}",
                resp.status().as_u16()
            );
        }
        let body: Value = resp.json().await.context("解析 GitHub Commit JSON 失败")?;
        let full_sha = body.get("sha").and_then(Value::as_str).unwrap_or("").trim();
        if full_sha.is_empty() {
            bail!("GitHub dev 提交响应缺少 sha");
        }
        let short_sha: String = full_sha.chars().take(7).collect();
        let message = body
            .pointer("/commit/message")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let published_at = body
            .pointer("/commit/committer/date")
            .and_then(Value::as_str)
            .map(str::to_string);
        let release_url = body
            .get("html_url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        let cur_commit = current_build_commit();
        let has_update = if cur_commit.is_empty() || cur_commit == "unknown" {
            true
        } else {
            !full_sha.starts_with(cur_commit) && !cur_commit.starts_with(&short_sha)
        };

        Ok(UpdateCheckInfo {
            channel: "dev".to_string(),
            latest_version: format!("dev-{}", short_sha),
            latest_commit: Some(short_sha),
            has_update,
            published_at,
            release_url,
            release_notes: message,
            binary_asset_name: None,
            binary_asset_url: None,
            checksums_url: None,
            checked_at: Utc::now(),
        })
    }
}

pub(crate) fn format_request_error(context_msg: &str, err: reqwest::Error) -> anyhow::Error {
    let sanitized = err.without_url();
    let mut chain = sanitized.to_string();
    let mut source = std::error::Error::source(&sanitized);
    while let Some(cause) = source {
        chain.push_str(": ");
        chain.push_str(&cause.to_string());
        source = cause.source();
    }
    anyhow!("{}: {}", context_msg, chain)
}

#[cfg_attr(not(test), allow(dead_code))]
fn build_github_client(cfg: &AppConfig) -> Result<reqwest::Client> {
    let policy = OutboundPolicy::from_config_and_env(
        cfg.server.block_private_outbound,
        &cfg.server.outbound_allowlist,
    );
    build_github_client_with_policy(cfg, policy)
}

fn build_outbound_client_builder(
    cfg: &AppConfig,
    policy: OutboundPolicy,
) -> Result<reqwest::ClientBuilder> {
    let proxy_url = cfg.google.proxy_url.trim();
    if !proxy_url.is_empty() {
        policy
            .validate_proxy_url(proxy_url)
            .map_err(|e| anyhow!("代理地址无效: {}", e))?;
    }
    let shared_policy = Arc::new(RwLock::new(policy));
    let mut builder = reqwest::Client::builder()
        .user_agent(format!("StrmFlow/{}", current_version()))
        .dns_resolver(Arc::new(ValidatingDnsResolver::new(shared_policy.clone())))
        .redirect(build_redirect_policy(shared_policy))
        .connect_timeout(Duration::from_secs(10));
    if !proxy_url.is_empty() {
        builder = builder.proxy(
            reqwest::Proxy::all(proxy_url)
                .map_err(|e| anyhow!("代理地址无效: {}", e.without_url()))?,
        );
    }
    Ok(builder)
}

fn build_github_client_with_policy(
    cfg: &AppConfig,
    policy: OutboundPolicy,
) -> Result<reqwest::Client> {
    build_outbound_client_builder(cfg, policy)?
        .timeout(Duration::from_secs(60))
        .build()
        .context("初始化更新 HTTP 客户端失败")
}

fn build_binary_download_client_with_policy(
    cfg: &AppConfig,
    policy: OutboundPolicy,
) -> Result<reqwest::Client> {
    build_outbound_client_builder(cfg, policy)?
        .read_timeout(Duration::from_secs(30))
        .timeout(BINARY_DOWNLOAD_TOTAL_TIMEOUT)
        .build()
        .context("初始化二进制下载 HTTP 客户端失败")
}

async fn trigger_watchtower_update(cfg: &AppConfig) -> Result<String> {
    let url = cfg.update.watchtower_url.trim();
    if url.is_empty() {
        bail!("未配置 Watchtower HTTP API 地址");
    }
    let policy = OutboundPolicy::from_config_and_env(
        cfg.server.block_private_outbound,
        &cfg.server.outbound_allowlist,
    );
    let validated = policy.validate_url(url)?;
    let shared_policy = Arc::new(RwLock::new(policy));
    let client = reqwest::Client::builder()
        .dns_resolver(Arc::new(ValidatingDnsResolver::new(shared_policy.clone())))
        .redirect(build_redirect_policy(shared_policy))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .build()
        .context("构建 Watchtower HTTP 客户端失败")?;

    let mut req = client.post(validated);
    let token = cfg.update.watchtower_token.trim();
    if !token.is_empty() {
        req = req.header("Authorization", format!("Bearer {}", token));
    }
    let resp = req.send().await.context("调用 Watchtower 更新接口失败")?;
    if !resp.status().is_success() {
        bail!("Watchtower 返回异常状态 HTTP {}", resp.status().as_u16());
    }
    Ok("已通过 Watchtower API 触发镜像拉取与容器滚动更新".to_string())
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let cleaned = raw
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()?
        .trim();
    let mut parts = cleaned.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_semver(candidate: &str, current: &str) -> bool {
    match (parse_semver(candidate), parse_semver(current)) {
        (Some(cand), Some(cur)) => cand > cur,
        _ => false,
    }
}

pub fn split_image_repo_and_tag(image_ref: &str) -> (String, String) {
    let without_digest = image_ref.trim().split('@').next().unwrap_or("").trim();
    let last_slash = without_digest.rfind('/');
    let last_colon = without_digest.rfind(':');
    match (last_slash, last_colon) {
        (Some(s), Some(c)) if c > s => (
            without_digest[..c].to_string(),
            without_digest[c + 1..].to_string(),
        ),
        (None, Some(c)) => (
            without_digest[..c].to_string(),
            without_digest[c + 1..].to_string(),
        ),
        _ => (without_digest.to_string(), "latest".to_string()),
    }
}

pub fn infer_channel_from_image_tag(image_ref: &str) -> Option<String> {
    let trimmed = image_ref.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (_, tag) = split_image_repo_and_tag(trimmed);
    let lower = tag.to_ascii_lowercase();
    if lower == "dev" || lower.starts_with("dev-") {
        Some("dev".to_string())
    } else {
        Some("stable".to_string())
    }
}

pub fn resolve_effective_channel(configured: &str, runtime_channel: &str) -> String {
    match configured.trim().to_ascii_lowercase().as_str() {
        "stable" => "stable".to_string(),
        "dev" => "dev".to_string(),
        _ => {
            if runtime_channel == "dev" {
                "dev".to_string()
            } else {
                "stable".to_string()
            }
        }
    }
}

pub fn build_target_image_for_channel(current_image: &str, channel: &str) -> String {
    let (repo, _) = split_image_repo_and_tag(current_image);
    let target_tag = if channel == "dev" { "dev" } else { "latest" };
    if repo.is_empty() {
        format!("ghcr.io/ringopipe/strmflow:{}", target_tag)
    } else {
        format!("{}:{}", repo, target_tag)
    }
}

pub fn is_pinned_version_tag(tag: &str) -> bool {
    let lower = tag.trim().to_ascii_lowercase();
    if lower.is_empty() || lower == "latest" || lower == "dev" {
        return false;
    }
    lower.starts_with("dev-")
        || parse_semver(&lower).is_some()
        || lower.chars().all(|c| c.is_ascii_digit() || c == '.')
}

pub fn compose_drift_warning_for_channel(
    current_image: &str,
    effective_channel: &str,
) -> Option<String> {
    let runtime_channel = infer_channel_from_image_tag(current_image)?;
    if runtime_channel != effective_channel {
        let (_, cur_tag) = split_image_repo_and_tag(current_image);
        let target_tag = if effective_channel == "dev" {
            "dev"
        } else {
            "latest"
        };
        return Some(format!(
            "当前容器以 :{}（{} 通道）启动，跨通道更新为 :{} 后，请同步修改宿主机 compose.yaml 中的镜像标签，否则下次执行 docker compose up -d 或在 Dockge 重建时会回退到 :{}",
            cur_tag, runtime_channel, target_tag, cur_tag
        ));
    }
    None
}

pub fn pinned_tag_warning_for_image(
    current_image: &str,
    effective_channel: &str,
) -> Option<String> {
    let (_, cur_tag) = split_image_repo_and_tag(current_image);
    if is_pinned_version_tag(&cur_tag) {
        let floating = if effective_channel == "dev" {
            "dev"
        } else {
            "latest"
        };
        return Some(format!(
            "当前容器镜像使用固定标签 :{}，建议将宿主机 compose.yaml 改为浮动标签 :{}，以确保面板更新与 Compose/Dockge 重建完全一致",
            cur_tag, floating
        ));
    }
    None
}

pub(crate) fn build_docker_socket_apply_result(
    outcome: docker::DockerSelfUpdateOutcome,
    latest_version: String,
    has_update: bool,
    target_image: &str,
) -> UpdateApplyResult {
    match outcome {
        docker::DockerSelfUpdateOutcome::AlreadyCurrentImage => {
            let message = if has_update {
                format!(
                    "已检测到新版本 {}，但远端镜像 ({}) 与当前容器一致；CI 镜像可能仍在构建发布中，请 3–5 分钟后重试",
                    latest_version, target_image
                )
            } else {
                format!("当前容器已是最新镜像 ({})", target_image)
            };
            UpdateApplyResult {
                started: false,
                will_restart: false,
                capability: UpdateCapability::DockerSocket,
                target_version: latest_version,
                message,
            }
        }
        docker::DockerSelfUpdateOutcome::Started(message) => UpdateApplyResult {
            started: true,
            will_restart: true,
            capability: UpdateCapability::DockerSocket,
            target_version: latest_version,
            message,
        },
    }
}

#[cfg(test)]
mod tests;
