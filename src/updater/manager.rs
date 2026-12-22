use super::binary;
use super::client::build_github_client_with_policy;
use super::docker;
use super::github::{fetch_latest_dev, fetch_latest_stable, DEFAULT_GITHUB_API_BASE};
use super::types::{
    current_build_channel, current_build_commit, current_version, process_boot_id,
    UpdateApplyResult, UpdateCapability, UpdateCheckInfo, UpdateStatusSnapshot,
    DEFAULT_GITHUB_REPO,
};
use super::version::{
    build_target_image_for_channel, compose_drift_warning_for_channel,
    infer_channel_from_image_tag, pinned_tag_warning_for_image, resolve_effective_channel,
};
use crate::models::AppConfig;
use crate::outbound::OutboundPolicy;
use anyhow::Result;
use parking_lot::{Mutex, RwLock};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

const DEFAULT_RESTART_LEASE: Duration = Duration::from_secs(120);
const DEFAULT_HELPER_POLL_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ApplyLockState {
    Idle,
    InFlight,
    RestartPending { expires_at: Instant },
}

pub(super) struct ApplyFailure {
    pub(super) capability: UpdateCapability,
    pub(super) outcome: &'static str,
    pub(super) err: anyhow::Error,
}

pub(super) struct ApplyGuard<'a> {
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
    pub(super) docker_socket_path: String,
    cached_checks: RwLock<HashMap<String, UpdateCheckInfo>>,
    pub(super) last_error: Arc<RwLock<Option<String>>>,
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
    pub(super) test_native_apply_result: Option<String>,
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

    pub(super) fn current_shutdown_rx(&self) -> Option<tokio::sync::watch::Receiver<bool>> {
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

    pub(super) fn try_acquire_apply_guard(&self) -> Option<ApplyGuard<'_>> {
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
    pub(super) fn finish_apply(
        &self,
        guard: ApplyGuard<'_>,
        res: Result<UpdateApplyResult>,
    ) -> Result<UpdateApplyResult> {
        self.finish_apply_with_helper(guard, res, None)
    }

    #[cfg(test)]
    pub(super) fn finish_apply_with_helper(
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

    pub(super) fn finish_apply_with_helper_timed(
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

    pub(super) async fn probe_docker_runtime(&self) -> Option<docker::DockerRuntimeInfo> {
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

    pub(super) async fn detect_capability(&self, cfg: &AppConfig) -> UpdateCapability {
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
            fetch_latest_dev(&self.github_api_base, &self.github_repo, &client, &policy).await
        } else {
            fetch_latest_stable(&self.github_api_base, &self.github_repo, &client, &policy).await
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
}
