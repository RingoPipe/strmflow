use crate::db::DriveWatchSnapshot;
use crate::engine::SyncCoordinator;
use crate::gdrive::PoolErrorKind;
use crate::models::{AppConfig, CloudStatusRule};
use chrono::Utc;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Notify;

const MAX_PENDING_POOL_ERRORS: usize = 256;
const MAX_TRACKED_RESOURCES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MountProbeStatus {
    pub rule_id: String,
    pub rule_name: String,
    pub healthy: bool,
    #[serde(default)]
    pub error: Option<String>,
    pub checked_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchHealthSummary {
    pub drive_id: String,
    pub drive_name: String,
    pub status: String,
    #[serde(default)]
    pub expires_at: Option<i64>,
    #[serde(default)]
    pub remaining_hours: Option<i64>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthTransition {
    Triggered,
    SuppressedCooldown,
    AlreadyUnhealthy,
    Recovered,
    StayedHealthy,
}

#[derive(Debug, Clone)]
pub(crate) struct PoolErrorSignal {
    pub(crate) account_id: String,
    pub(crate) drive_id: String,
    pub(crate) kind: PoolErrorKind,
    pub(crate) raw_err: String,
}

#[derive(Debug, Clone, Default)]
struct ResourceHealthEntry {
    unhealthy: bool,
    alert_active: bool,
    last_alert_at: Option<Instant>,
    last_reason: Option<String>,
}

#[derive(Debug, Clone)]
struct WatchFailureEntry {
    drive_name: String,
    status: String,
    error: String,
}

#[derive(Default)]
struct HealthMonitorInner {
    resources: HashMap<String, ResourceHealthEntry>,
    mount_probes: HashMap<String, MountProbeStatus>,
    watch_failures: HashMap<String, WatchFailureEntry>,
    pending_pool_errors: HashMap<(String, &'static str), PoolErrorSignal>,
}

#[derive(Clone)]
pub struct HealthMonitor {
    inner: Arc<Mutex<HealthMonitorInner>>,
    pool_error_notify: Arc<Notify>,
}

impl Default for HealthMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl HealthMonitor {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(HealthMonitorInner::default())),
            pool_error_notify: Arc::new(Notify::new()),
        }
    }

    pub(crate) fn enqueue_pool_error(&self, signal: PoolErrorSignal) {
        if !matches!(
            signal.kind,
            PoolErrorKind::AuthDead | PoolErrorKind::DailyQuota
        ) {
            return;
        }
        let key = (signal.account_id.clone(), signal.kind.as_metric_label());
        let accepted = {
            let mut guard = self.inner.lock();
            if guard.pending_pool_errors.contains_key(&key)
                || guard.pending_pool_errors.len() < MAX_PENDING_POOL_ERRORS
            {
                guard.pending_pool_errors.insert(key, signal);
                true
            } else {
                false
            }
        };
        if accepted {
            self.pool_error_notify.notify_one();
        }
    }

    pub(crate) fn drain_pool_error_signals(&self) -> Vec<PoolErrorSignal> {
        let mut guard = self.inner.lock();
        let drained = std::mem::take(&mut guard.pending_pool_errors);
        let mut signals: Vec<PoolErrorSignal> = drained.into_values().collect();
        signals.sort_by(|a, b| {
            a.account_id
                .cmp(&b.account_id)
                .then_with(|| a.kind.as_metric_label().cmp(b.kind.as_metric_label()))
        });
        signals
    }

    pub async fn wait_pool_error_signal(&self) {
        self.pool_error_notify.notified().await;
    }

    /// Evaluates a resource health transition using edge-triggered cooldown gating.
    pub fn evaluate_transition(
        &self,
        key: &str,
        unhealthy: bool,
        reason: Option<String>,
        now: Instant,
        cooldown: Duration,
    ) -> HealthTransition {
        let mut guard = self.inner.lock();
        if !guard.resources.contains_key(key) && guard.resources.len() >= MAX_TRACKED_RESOURCES {
            guard
                .resources
                .retain(|_, entry| entry.unhealthy || entry.alert_active);
            if guard.resources.len() >= MAX_TRACKED_RESOURCES {
                if let Some(evict_key) = guard.resources.keys().next().cloned() {
                    guard.resources.remove(&evict_key);
                }
            }
        }
        let entry = if let Some(existing) = guard.resources.get_mut(key) {
            existing
        } else {
            guard.resources.entry(key.to_string()).or_default()
        };
        if unhealthy {
            if entry.unhealthy {
                entry.last_reason = reason;
                return HealthTransition::AlreadyUnhealthy;
            }
            entry.unhealthy = true;
            entry.last_reason = reason;
            if let Some(last) = entry.last_alert_at {
                if now.saturating_duration_since(last) < cooldown {
                    entry.alert_active = false;
                    return HealthTransition::SuppressedCooldown;
                }
            }
            entry.last_alert_at = Some(now);
            entry.alert_active = true;
            HealthTransition::Triggered
        } else if entry.unhealthy {
            entry.unhealthy = false;
            entry.last_reason = None;
            if entry.alert_active {
                entry.alert_active = false;
                HealthTransition::Recovered
            } else {
                HealthTransition::StayedHealthy
            }
        } else {
            HealthTransition::StayedHealthy
        }
    }

    pub fn record_mount_probe(&self, status: MountProbeStatus) {
        let mut guard = self.inner.lock();
        guard.mount_probes.insert(status.rule_id.clone(), status);
    }

    pub fn prune_mount_probes(&self, active_rule_ids: &HashSet<String>) {
        let mut guard = self.inner.lock();
        guard
            .mount_probes
            .retain(|rule_id, _| active_rule_ids.contains(rule_id));
        guard.resources.retain(|key, _| {
            key.strip_prefix("mount:")
                .map(|rule_id| active_rule_ids.contains(rule_id))
                .unwrap_or(true)
        });
    }

    pub fn failed_mount_probes(&self) -> Vec<MountProbeStatus> {
        let guard = self.inner.lock();
        let mut failed: Vec<MountProbeStatus> = guard
            .mount_probes
            .values()
            .filter(|s| !s.healthy)
            .cloned()
            .collect();
        failed.sort_by(|a, b| a.rule_id.cmp(&b.rule_id));
        failed
    }

    pub fn record_watch_failure(
        &self,
        drive_id: &str,
        drive_name: &str,
        status: &str,
        error: &str,
    ) {
        let mut guard = self.inner.lock();
        guard.watch_failures.insert(
            drive_id.to_string(),
            WatchFailureEntry {
                drive_name: drive_name.to_string(),
                status: status.to_string(),
                error: error.to_string(),
            },
        );
    }

    pub fn clear_watch_failure(&self, drive_id: &str) {
        let mut guard = self.inner.lock();
        guard.watch_failures.remove(drive_id);
    }

    pub fn clear_watch_health(&self, drive_id: &str) {
        let mut guard = self.inner.lock();
        guard.watch_failures.remove(drive_id);
        guard.resources.remove(&format!("watch:{}", drive_id));
    }

    pub fn prune_watch_failures(&self, active_drive_ids: &HashSet<String>) {
        let mut guard = self.inner.lock();
        guard
            .watch_failures
            .retain(|drive_id, _| active_drive_ids.contains(drive_id));
        guard.resources.retain(|key, _| {
            key.strip_prefix("watch:")
                .map(|drive_id| active_drive_ids.contains(drive_id))
                .unwrap_or(true)
        });
    }

    pub fn collect_watch_alerts(
        &self,
        drives: &[DriveWatchSnapshot],
        warn_hours: u64,
        now_epoch_ms: i64,
    ) -> Vec<WatchHealthSummary> {
        let failures = self.inner.lock().watch_failures.clone();
        let warn_window_ms =
            i64::try_from(warn_hours.saturating_mul(3600).saturating_mul(1000)).unwrap_or(i64::MAX);
        let mut alerts = Vec::new();
        let mut seen = HashSet::new();

        for drive in drives {
            if let Some(fail) = failures.get(&drive.drive_id) {
                let remaining_hours = drive
                    .watch_expiration
                    .map(|exp| exp.saturating_sub(now_epoch_ms) / 3_600_000);
                alerts.push(WatchHealthSummary {
                    drive_id: drive.drive_id.clone(),
                    drive_name: drive.drive_name.clone(),
                    status: fail.status.clone(),
                    expires_at: drive.watch_expiration,
                    remaining_hours,
                    error: Some(fail.error.clone()),
                });
                seen.insert(drive.drive_id.clone());
                continue;
            }
            if drive.watch_channel_id.is_empty() {
                continue;
            }
            if let Some(exp_ms) = drive.watch_expiration {
                let remaining_ms = exp_ms.saturating_sub(now_epoch_ms);
                if remaining_ms <= 0 {
                    alerts.push(WatchHealthSummary {
                        drive_id: drive.drive_id.clone(),
                        drive_name: drive.drive_name.clone(),
                        status: "expired".to_string(),
                        expires_at: Some(exp_ms),
                        remaining_hours: Some(0),
                        error: None,
                    });
                    seen.insert(drive.drive_id.clone());
                } else if warn_window_ms > 0 && remaining_ms <= warn_window_ms {
                    alerts.push(WatchHealthSummary {
                        drive_id: drive.drive_id.clone(),
                        drive_name: drive.drive_name.clone(),
                        status: "expiring_soon".to_string(),
                        expires_at: Some(exp_ms),
                        remaining_hours: Some(remaining_ms.saturating_add(3_599_999) / 3_600_000),
                        error: None,
                    });
                    seen.insert(drive.drive_id.clone());
                }
            }
        }

        for (drive_id, fail) in failures {
            if seen.contains(&drive_id) {
                continue;
            }
            alerts.push(WatchHealthSummary {
                drive_id,
                drive_name: fail.drive_name,
                status: fail.status,
                expires_at: None,
                remaining_hours: None,
                error: Some(fail.error),
            });
        }

        alerts.sort_by(|a, b| a.drive_id.cmp(&b.drive_id));
        alerts
    }

    fn unhealthy_keys_with_prefix(&self, prefix: &str) -> Vec<String> {
        let guard = self.inner.lock();
        guard
            .resources
            .iter()
            .filter(|(k, v)| v.unhealthy && k.starts_with(prefix))
            .map(|(k, _)| k.clone())
            .collect()
    }
}

struct PoolRatioAlert<'a> {
    pool_id: &'a str,
    pool_name: &'a str,
    healthy: usize,
    total_enabled: usize,
    ratio: f64,
    now: Instant,
    cooldown: Duration,
    now_iso: &'a str,
}

fn cooldown_from_config(cfg: &AppConfig) -> Duration {
    Duration::from_secs(cfg.health_monitor.alert_cooldown_secs)
}

fn count_pool_health(
    accounts: &[crate::models::GoogleAccount],
    member_ids: Option<&HashSet<&str>>,
    status_by_id: &HashMap<&str, &str>,
) -> (usize, usize) {
    let mut total_enabled = 0usize;
    let mut healthy = 0usize;
    for acc in accounts {
        if !acc.enabled {
            continue;
        }
        if let Some(ids) = member_ids {
            if !ids.contains(acc.id.as_str()) {
                continue;
            }
        }
        total_enabled += 1;
        if status_by_id.get(acc.id.as_str()).copied() == Some("healthy") {
            healthy += 1;
        }
    }
    (healthy, total_enabled)
}

impl SyncCoordinator {
    pub fn health_monitor(&self) -> &HealthMonitor {
        &self.health_monitor
    }

    pub async fn wait_pool_error_signal(&self) {
        self.health_monitor.wait_pool_error_signal().await;
    }

    pub async fn drain_pending_pool_errors(&self) {
        loop {
            if self.is_shutting_down() {
                break;
            }
            let signals = self.health_monitor.drain_pool_error_signals();
            if signals.is_empty() {
                break;
            }
            for sig in signals {
                if self.is_shutting_down() {
                    return;
                }
                self.process_pool_error(&sig.account_id, &sig.drive_id, sig.kind, &sig.raw_err)
                    .await;
            }
        }
    }

    pub async fn process_pool_error(
        &self,
        account_id: &str,
        drive_id: &str,
        kind: PoolErrorKind,
        raw_err: &str,
    ) {
        if self.is_shutting_down()
            || !matches!(kind, PoolErrorKind::AuthDead | PoolErrorKind::DailyQuota)
        {
            return;
        }
        let Ok(cfg) = self.db.load_config() else {
            return;
        };
        let cooldown = cooldown_from_config(&cfg);
        let now = Instant::now();
        let now_iso = Utc::now().to_rfc3339();
        let kind_label = kind.as_metric_label();
        let safe_raw_err = crate::engine::logging::redact_sensitive_text(raw_err.trim());
        let reason = if safe_raw_err.is_empty() {
            kind_label.to_string()
        } else {
            format!("{}: {}", kind_label, safe_raw_err)
        };

        let accounts = self.db.list_accounts().await.unwrap_or_default();
        let pools = self.db.list_pools().await.unwrap_or_default();
        if self.is_shutting_down() {
            return;
        }
        let account_name = accounts
            .iter()
            .find(|a| a.id == account_id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| account_id.to_string());
        let matched_pool_id = pools
            .iter()
            .find(|p| p.account_ids.iter().any(|id| id == account_id))
            .map(|p| p.id.clone());

        let account_key = format!("account:{}", account_id);
        let acc_transition = self.health_monitor.evaluate_transition(
            &account_key,
            true,
            Some(reason.clone()),
            now,
            cooldown,
        );
        if acc_transition == HealthTransition::Triggered {
            let title = match kind {
                PoolErrorKind::AuthDead => "StrmFlow Google 账号授权失效告警",
                PoolErrorKind::DailyQuota => "StrmFlow Google 账号每日配额耗尽告警",
                _ => "StrmFlow Google 账号异常告警",
            };
            let body = format!(
                "账号 '{}' ({}) 状态异常：{}",
                account_name, account_id, reason
            );
            self.emit_log("WARN", "HealthMonitor", &body);
            let _ = self
                .dispatcher
                .broadcast_notification(
                    &cfg,
                    &self.gdrive.get_client(),
                    "system_health",
                    title,
                    &body,
                )
                .await;
            self.emit_internal_event(
                "pool_degraded",
                if drive_id.is_empty() {
                    None
                } else {
                    Some(drive_id.to_string())
                },
                None,
                json!({
                    "resource_key": account_key,
                    "resource_id": account_id,
                    "account_id": account_id,
                    "pool_id": matched_pool_id,
                    "kind": kind_label,
                    "reason": reason,
                    "timestamp": now_iso,
                    "recovered": false,
                }),
            );
        }

        self.evaluate_pool_ratios(&cfg, &accounts, &pools, now, &now_iso)
            .await;
    }

    async fn evaluate_pool_ratios(
        &self,
        cfg: &AppConfig,
        accounts: &[crate::models::GoogleAccount],
        pools: &[crate::models::AccountPool],
        now: Instant,
        now_iso: &str,
    ) {
        if accounts.is_empty() || self.is_shutting_down() {
            return;
        }
        let raw_threshold = cfg.health_monitor.pool_healthy_ratio_threshold;
        if !raw_threshold.is_finite() || raw_threshold <= 0.0 {
            return;
        }
        let threshold = raw_threshold.min(1.0);
        let cooldown = cooldown_from_config(cfg);
        let snapshots = self.gdrive.pool().get_account_health_snapshots(accounts);
        let status_by_id: HashMap<&str, &str> = snapshots
            .iter()
            .map(|s| (s.account_id.as_str(), s.status.as_str()))
            .collect();

        if pools.is_empty() {
            let (healthy, total_enabled) = count_pool_health(accounts, None, &status_by_id);
            if total_enabled == 0 {
                return;
            }
            let ratio = healthy as f64 / total_enabled as f64;
            if ratio < threshold {
                self.trigger_pool_ratio_alert(
                    cfg,
                    PoolRatioAlert {
                        pool_id: "default",
                        pool_name: "默认账号池",
                        healthy,
                        total_enabled,
                        ratio,
                        now,
                        cooldown,
                        now_iso,
                    },
                )
                .await;
            }
            return;
        }

        for pool in pools {
            if self.is_shutting_down() {
                return;
            }
            let member_ids: HashSet<&str> = pool.account_ids.iter().map(String::as_str).collect();
            let (healthy, total_enabled) =
                count_pool_health(accounts, Some(&member_ids), &status_by_id);
            if total_enabled == 0 {
                continue;
            }
            let ratio = healthy as f64 / total_enabled as f64;
            if ratio < threshold {
                self.trigger_pool_ratio_alert(
                    cfg,
                    PoolRatioAlert {
                        pool_id: &pool.id,
                        pool_name: &pool.name,
                        healthy,
                        total_enabled,
                        ratio,
                        now,
                        cooldown,
                        now_iso,
                    },
                )
                .await;
            }
        }
    }

    async fn trigger_pool_ratio_alert(&self, cfg: &AppConfig, alert: PoolRatioAlert<'_>) {
        let pool_key = format!("pool:{}", alert.pool_id);
        let reason = format!(
            "健康账号比例 {:.0}% ({}/{}) 低于阈值 {:.0}%",
            alert.ratio * 100.0,
            alert.healthy,
            alert.total_enabled,
            cfg.health_monitor.pool_healthy_ratio_threshold * 100.0
        );
        if self.health_monitor.evaluate_transition(
            &pool_key,
            true,
            Some(reason.clone()),
            alert.now,
            alert.cooldown,
        ) == HealthTransition::Triggered
        {
            let body = format!(
                "账号池 '{}' ({}) 发生降级：{}",
                alert.pool_name, alert.pool_id, reason
            );
            self.emit_log("WARN", "HealthMonitor", &body);
            let _ = self
                .dispatcher
                .broadcast_notification(
                    cfg,
                    &self.gdrive.get_client(),
                    "system_health",
                    "StrmFlow 账号池健康度降级告警",
                    &body,
                )
                .await;
            self.emit_internal_event(
                "pool_degraded",
                None,
                None,
                json!({
                    "resource_key": pool_key,
                    "resource_id": alert.pool_id,
                    "pool_id": alert.pool_id,
                    "healthy_count": alert.healthy,
                    "total_enabled": alert.total_enabled,
                    "healthy_ratio": alert.ratio,
                    "threshold": cfg.health_monitor.pool_healthy_ratio_threshold,
                    "reason": reason,
                    "timestamp": alert.now_iso,
                    "recovered": false,
                }),
            );
        }
    }

    pub async fn evaluate_pool_recovery(&self, cfg: &AppConfig) {
        if self.is_shutting_down() {
            return;
        }
        let unhealthy_accounts = self.health_monitor.unhealthy_keys_with_prefix("account:");
        let unhealthy_pools = self.health_monitor.unhealthy_keys_with_prefix("pool:");
        if unhealthy_accounts.is_empty() && unhealthy_pools.is_empty() {
            return;
        }
        let Ok(accounts) = self.db.list_accounts().await else {
            return;
        };
        let account_ids: HashSet<&str> = accounts.iter().map(|a| a.id.as_str()).collect();
        let snapshots = self.gdrive.pool().get_account_health_snapshots(&accounts);
        let status_by_id: HashMap<&str, &str> = snapshots
            .iter()
            .map(|s| (s.account_id.as_str(), s.status.as_str()))
            .collect();
        let now = Instant::now();
        let cooldown = cooldown_from_config(cfg);

        for key in unhealthy_accounts {
            if self.is_shutting_down() {
                return;
            }
            let acc_id = key.strip_prefix("account:").unwrap_or(&key);
            if !account_ids.contains(acc_id) {
                self.health_monitor.inner.lock().resources.remove(&key);
                continue;
            }
            if status_by_id.get(acc_id).copied() == Some("healthy")
                && self
                    .health_monitor
                    .evaluate_transition(&key, false, None, now, cooldown)
                    == HealthTransition::Recovered
            {
                let body = format!("Google 账号 '{}' 已恢复健康状态", acc_id);
                self.emit_log("SUCCESS", "HealthMonitor", &body);
                let _ = self
                    .dispatcher
                    .broadcast_notification(
                        cfg,
                        &self.gdrive.get_client(),
                        "system_health",
                        "StrmFlow Google 账号恢复通知",
                        &body,
                    )
                    .await;
            }
        }

        if !unhealthy_pools.is_empty() {
            let Ok(pools) = self.db.list_pools().await else {
                return;
            };
            let raw_threshold = cfg.health_monitor.pool_healthy_ratio_threshold;
            let threshold_valid = raw_threshold.is_finite();
            let threshold = raw_threshold.min(1.0);
            for key in unhealthy_pools {
                if self.is_shutting_down() {
                    return;
                }
                let pool_id = key.strip_prefix("pool:").unwrap_or(&key);
                let (healthy, total_enabled) = if pool_id == "default" && pools.is_empty() {
                    count_pool_health(&accounts, None, &status_by_id)
                } else if let Some(pool) = pools.iter().find(|p| p.id == pool_id) {
                    let ids: HashSet<&str> = pool.account_ids.iter().map(String::as_str).collect();
                    count_pool_health(&accounts, Some(&ids), &status_by_id)
                } else {
                    self.health_monitor.inner.lock().resources.remove(&key);
                    continue;
                };
                if threshold_valid
                    && total_enabled > 0
                    && (healthy as f64 / total_enabled as f64) >= threshold
                    && self
                        .health_monitor
                        .evaluate_transition(&key, false, None, now, cooldown)
                        == HealthTransition::Recovered
                {
                    let body = format!(
                        "账号池 '{}' 已恢复健康 ({}/{})",
                        pool_id, healthy, total_enabled
                    );
                    self.emit_log("SUCCESS", "HealthMonitor", &body);
                    let _ = self
                        .dispatcher
                        .broadcast_notification(
                            cfg,
                            &self.gdrive.get_client(),
                            "system_health",
                            "StrmFlow 账号池恢复通知",
                            &body,
                        )
                        .await;
                }
            }
        }
    }

    pub(crate) fn notify_watch_failure_async(
        &self,
        drive_id: &str,
        drive_name: &str,
        reason: &str,
    ) {
        self.health_monitor
            .record_watch_failure(drive_id, drive_name, "renewal_failed", reason);
        if tokio::runtime::Handle::try_current().is_err() || self.is_shutting_down() {
            return;
        }
        let coord = self.clone();
        let did = drive_id.to_string();
        let dname = drive_name.to_string();
        let err = reason.to_string();
        let _ = self.spawn_background_task(async move {
            coord.report_watch_renewal_failure(&did, &dname, &err).await;
        });
    }

    pub async fn report_watch_renewal_failure(
        &self,
        drive_id: &str,
        drive_name: &str,
        reason: &str,
    ) {
        self.report_watch_issue(drive_id, drive_name, "renewal_failed", reason)
            .await;
    }

    pub async fn report_watch_non_https_skipped(
        &self,
        drive_id: &str,
        drive_name: &str,
        public_url: &str,
    ) {
        let safe_url = crate::engine::logging::redact_sensitive_text(public_url.trim());
        let reason = if safe_url.is_empty() {
            "未配置 HTTPS 公网地址 (public_url)，已跳过 Watch 通道自动续期".to_string()
        } else {
            format!(
                "公网地址 '{}' 非 HTTPS，已跳过 Watch 通道自动续期",
                safe_url
            )
        };
        self.report_watch_issue(drive_id, drive_name, "non_https_skipped", &reason)
            .await;
    }

    async fn report_watch_issue(
        &self,
        drive_id: &str,
        drive_name: &str,
        status: &str,
        reason: &str,
    ) {
        let safe_reason = crate::engine::logging::redact_sensitive_text(reason);
        self.health_monitor
            .record_watch_failure(drive_id, drive_name, status, &safe_reason);
        if self.is_shutting_down() {
            return;
        }
        let Ok(cfg) = self.db.load_config() else {
            return;
        };
        let key = format!("watch:{}", drive_id);
        let transition = self.health_monitor.evaluate_transition(
            &key,
            true,
            Some(safe_reason.clone()),
            Instant::now(),
            cooldown_from_config(&cfg),
        );
        if transition == HealthTransition::Triggered {
            let body = format!(
                "网盘 '{}' ({}) Push Watch 通道续期异常：{}",
                drive_name, drive_id, safe_reason
            );
            let _ = self
                .dispatcher
                .broadcast_notification(
                    &cfg,
                    &self.gdrive.get_client(),
                    "system_health",
                    "StrmFlow Push Watch 续期告警",
                    &body,
                )
                .await;
            self.emit_internal_event(
                "watch_renewal_failed",
                Some(drive_id.to_string()),
                None,
                json!({
                    "resource_key": key,
                    "resource_id": drive_id,
                    "drive_id": drive_id,
                    "drive_name": drive_name,
                    "status": status,
                    "reason": safe_reason,
                    "timestamp": Utc::now().to_rfc3339(),
                    "recovered": false,
                }),
            );
        }
    }

    pub async fn report_watch_renewal_recovered(&self, drive_id: &str, drive_name: &str) {
        self.health_monitor.clear_watch_failure(drive_id);
        if self.is_shutting_down() {
            return;
        }
        let Ok(cfg) = self.db.load_config() else {
            return;
        };
        let key = format!("watch:{}", drive_id);
        if self.health_monitor.evaluate_transition(
            &key,
            false,
            None,
            Instant::now(),
            cooldown_from_config(&cfg),
        ) == HealthTransition::Recovered
        {
            let body = format!(
                "网盘 '{}' ({}) Push Watch 通道已恢复正常续期",
                drive_name, drive_id
            );
            self.emit_log("SUCCESS", "HealthMonitor", &body);
            let _ = self
                .dispatcher
                .broadcast_notification(
                    &cfg,
                    &self.gdrive.get_client(),
                    "system_health",
                    "StrmFlow Push Watch 恢复通知",
                    &body,
                )
                .await;
        }
    }

    pub async fn report_mount_probe_result(
        &self,
        cfg: &AppConfig,
        rule: &CloudStatusRule,
        result: anyhow::Result<()>,
    ) {
        let now_iso = Utc::now().to_rfc3339();
        let now = Instant::now();
        let cooldown = cooldown_from_config(cfg);
        let key = format!("mount:{}", rule.id);

        match result {
            Ok(()) => {
                self.health_monitor.record_mount_probe(MountProbeStatus {
                    rule_id: rule.id.clone(),
                    rule_name: rule.name.clone(),
                    healthy: true,
                    error: None,
                    checked_at: now_iso,
                });
                if self.is_shutting_down() {
                    return;
                }
                if self
                    .health_monitor
                    .evaluate_transition(&key, false, None, now, cooldown)
                    == HealthTransition::Recovered
                {
                    let body = format!("挂载点检测 '{}' ({}) 已恢复健康", rule.name, rule.id);
                    self.emit_log("SUCCESS", "HealthMonitor", &body);
                    let _ = self
                        .dispatcher
                        .broadcast_notification(
                            cfg,
                            &self.gdrive.get_client(),
                            "system_health",
                            "StrmFlow 挂载点恢复通知",
                            &body,
                        )
                        .await;
                }
            }
            Err(err) => {
                let err_msg = crate::engine::logging::redact_sensitive_text(&err.to_string());
                self.health_monitor.record_mount_probe(MountProbeStatus {
                    rule_id: rule.id.clone(),
                    rule_name: rule.name.clone(),
                    healthy: false,
                    error: Some(err_msg.clone()),
                    checked_at: now_iso.clone(),
                });
                if self.is_shutting_down() {
                    return;
                }
                if self.health_monitor.evaluate_transition(
                    &key,
                    true,
                    Some(err_msg.clone()),
                    now,
                    cooldown,
                ) == HealthTransition::Triggered
                {
                    let body = format!(
                        "挂载点检测 '{}' ({}) 异常掉盘：{}",
                        rule.name, rule.id, err_msg
                    );
                    self.emit_log("ERROR", "HealthMonitor", &body);
                    let _ = self
                        .dispatcher
                        .broadcast_notification(
                            cfg,
                            &self.gdrive.get_client(),
                            "system_health",
                            "StrmFlow 挂载点掉盘告警",
                            &body,
                        )
                        .await;
                    self.emit_internal_event(
                        "mount_dropped",
                        None,
                        None,
                        json!({
                            "resource_key": key,
                            "resource_id": rule.id,
                            "mount_rule_id": rule.id,
                            "rule_name": rule.name,
                            "reason": err_msg,
                            "timestamp": now_iso,
                            "recovered": false,
                        }),
                    );
                }
            }
        }
    }

    pub(in crate::engine) async fn report_mount_guard_config_error(
        &self,
        cfg: &AppConfig,
        task_id: &str,
        group_id: &str,
        alert: &str,
    ) {
        if self.is_shutting_down() {
            return;
        }
        let safe_alert = crate::engine::logging::redact_sensitive_text(alert);
        let key = format!("mount_guard:{}:{}", task_id, group_id);
        if self.health_monitor.evaluate_transition(
            &key,
            true,
            Some(safe_alert.clone()),
            Instant::now(),
            cooldown_from_config(cfg),
        ) == HealthTransition::Triggered
        {
            let _ = self
                .dispatcher
                .broadcast_notification(
                    cfg,
                    &self.gdrive.get_client(),
                    "system_health",
                    "StrmFlow 掉盘拦截告警",
                    &safe_alert,
                )
                .await;
        }
    }

    pub(in crate::engine) fn clear_mount_guard_config_error(&self, task_id: &str, group_id: &str) {
        let key = format!("mount_guard:{}:{}", task_id, group_id);
        self.health_monitor.inner.lock().resources.remove(&key);
    }

    pub fn clear_watch_health(&self, drive_id: &str) {
        self.health_monitor.clear_watch_health(drive_id);
    }

    pub fn prune_watch_failures(&self, active_drive_ids: &HashSet<String>) {
        self.health_monitor.prune_watch_failures(active_drive_ids);
    }

    pub fn failed_mount_probes(&self) -> Vec<MountProbeStatus> {
        self.health_monitor.failed_mount_probes()
    }

    pub fn prune_mount_probes(&self, active_rule_ids: &HashSet<String>) {
        self.health_monitor.prune_mount_probes(active_rule_ids);
    }

    pub fn collect_watch_alerts(
        &self,
        drives: &[DriveWatchSnapshot],
        warn_hours: u64,
    ) -> Vec<WatchHealthSummary> {
        let now_epoch_ms = Utc::now().timestamp_millis();
        self.health_monitor
            .collect_watch_alerts(drives, warn_hours, now_epoch_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::{GoogleAccount, GoogleAuthType};
    use axum::{routing::post, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::net::TcpListener;

    async fn spawn_notify_sink() -> (String, Arc<AtomicUsize>) {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = Arc::clone(&hits);
        let app = Router::new().route(
            "/notify",
            post(move || {
                let hits = Arc::clone(&hits_clone);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    "ok"
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (format!("http://{}/notify", addr), hits)
    }

    async fn build_test_coord(
        notify_url: &str,
    ) -> (
        SyncCoordinator,
        tempfile::TempDir,
        Arc<Mutex<Vec<(String, serde_json::Value)>>>,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.db")).unwrap();
        let mut cfg = AppConfig::default();
        cfg.server.block_private_outbound = false;
        cfg.custom_notify.enabled = true;
        cfg.custom_notify.url = notify_url.to_string();
        cfg.health_monitor.alert_cooldown_secs = 900;
        cfg.health_monitor.pool_healthy_ratio_threshold = 0.6;
        db.save_config(&cfg).await.unwrap();

        let gdrive = GoogleDriveHub::new_with_policy("", 4.0, false, &[]).unwrap();
        let dispatcher = IntegrationDispatcher::new_with_policy(false, &[]).unwrap();
        let events: Arc<Mutex<Vec<(String, serde_json::Value)>>> = Arc::new(Mutex::new(Vec::new()));
        let events_sink = Arc::clone(&events);
        let coord = SyncCoordinator::new(db, gdrive, dispatcher).with_internal_event_sink(
            Arc::new(move |_coord, event_type, _drive_id, _task_id, payload| {
                events_sink.lock().push((event_type, payload));
            }),
        );
        (coord, dir, events)
    }

    #[test]
    fn test_health_monitor_edge_triggered_cooldown_and_recovery() {
        let monitor = HealthMonitor::new();
        let t0 = Instant::now();
        let cooldown = Duration::from_secs(900);

        assert_eq!(
            monitor.evaluate_transition("mount:r1", true, Some("missing".into()), t0, cooldown),
            HealthTransition::Triggered
        );
        assert_eq!(
            monitor.evaluate_transition(
                "mount:r1",
                true,
                Some("missing".into()),
                t0 + Duration::from_secs(10),
                cooldown
            ),
            HealthTransition::AlreadyUnhealthy
        );
        assert_eq!(
            monitor.evaluate_transition(
                "mount:r1",
                false,
                None,
                t0 + Duration::from_secs(20),
                cooldown
            ),
            HealthTransition::Recovered
        );
        assert_eq!(
            monitor.evaluate_transition(
                "mount:r1",
                false,
                None,
                t0 + Duration::from_secs(30),
                cooldown
            ),
            HealthTransition::StayedHealthy
        );
        assert_eq!(
            monitor.evaluate_transition(
                "mount:r1",
                true,
                Some("flap".into()),
                t0 + Duration::from_secs(60),
                cooldown
            ),
            HealthTransition::SuppressedCooldown
        );
        assert_eq!(
            monitor.evaluate_transition(
                "mount:r1",
                false,
                None,
                t0 + Duration::from_secs(70),
                cooldown
            ),
            HealthTransition::StayedHealthy
        );
        assert_eq!(
            monitor.evaluate_transition(
                "mount:r1",
                true,
                Some("after_cd".into()),
                t0 + Duration::from_secs(901),
                cooldown
            ),
            HealthTransition::Triggered
        );
        assert_eq!(
            monitor.evaluate_transition(
                "mount:r1",
                false,
                None,
                t0 + Duration::from_secs(910),
                cooldown
            ),
            HealthTransition::Recovered
        );
    }

    #[test]
    fn test_pool_error_queue_coalesces_and_bounds_signals() {
        let monitor = HealthMonitor::new();
        for i in 0..10 {
            monitor.enqueue_pool_error(PoolErrorSignal {
                account_id: "acc-dup".to_string(),
                drive_id: "drv-1".to_string(),
                kind: PoolErrorKind::AuthDead,
                raw_err: format!("err-{}", i),
            });
        }
        let drained = monitor.drain_pool_error_signals();
        assert_eq!(drained.len(), 1);
        assert_eq!(drained[0].account_id, "acc-dup");
        assert_eq!(drained[0].raw_err, "err-9");

        for i in 0..(MAX_PENDING_POOL_ERRORS + 32) {
            monitor.enqueue_pool_error(PoolErrorSignal {
                account_id: format!("acc-{:04}", i),
                drive_id: "drv-1".to_string(),
                kind: PoolErrorKind::DailyQuota,
                raw_err: "quota".to_string(),
            });
        }
        let bounded = monitor.drain_pool_error_signals();
        assert_eq!(bounded.len(), MAX_PENDING_POOL_ERRORS);
    }

    #[test]
    fn test_watch_health_clear_and_prune_removes_ghost_alerts() {
        let monitor = HealthMonitor::new();
        let t0 = Instant::now();
        let cooldown = Duration::from_secs(900);

        monitor.record_watch_failure("drv-1", "Drive 1", "renewal_failed", "403");
        monitor.record_watch_failure("drv-2", "Drive 2", "non_https_skipped", "http");
        assert_eq!(
            monitor.evaluate_transition("watch:drv-1", true, Some("403".into()), t0, cooldown),
            HealthTransition::Triggered
        );

        monitor.clear_watch_health("drv-1");
        let alerts = monitor.collect_watch_alerts(&[], 12, 0);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].drive_id, "drv-2");
        assert_eq!(
            monitor.evaluate_transition("watch:drv-1", true, Some("403".into()), t0, cooldown),
            HealthTransition::Triggered
        );

        let active: HashSet<String> = HashSet::new();
        monitor.prune_watch_failures(&active);
        assert!(monitor.collect_watch_alerts(&[], 12, 0).is_empty());
    }

    #[tokio::test]
    async fn test_pool_error_emits_once_and_recovers() {
        let (url, notify_hits) = spawn_notify_sink().await;
        let (coord, _dir, events) = build_test_coord(&url).await;

        for (id, name) in [("acc-1", "Acc 1"), ("acc-2", "Acc 2")] {
            coord
                .db
                .upsert_account(&GoogleAccount {
                    id: id.to_string(),
                    name: name.to_string(),
                    email: format!("{}@example.com", id),
                    auth_type: GoogleAuthType::OAuth,
                    client_id: String::new(),
                    client_secret: String::new(),
                    refresh_token: String::new(),
                    sa_private_key: String::new(),
                    sa_project_id: String::new(),
                    sa_token_uri: String::new(),
                    qps_limit: None,
                    oauth_scopes: String::new(),
                    enabled: true,
                    read_only_lock: true,
                    created_at: Utc::now(),
                })
                .await
                .unwrap();
        }

        coord.gdrive.pool().record_pool_error(
            "acc-1",
            "drv-1",
            PoolErrorKind::AuthDead,
            15,
            "invalid_grant",
        );
        coord.gdrive.pool().record_pool_error(
            "acc-1",
            "drv-1",
            PoolErrorKind::AuthDead,
            15,
            "invalid_grant",
        );
        coord.drain_pending_pool_errors().await;

        let captured = events.lock().clone();
        let account_events = captured
            .iter()
            .filter(|(et, pl)| {
                et == "pool_degraded"
                    && pl.get("account_id").and_then(|v| v.as_str()) == Some("acc-1")
            })
            .count();
        let pool_events = captured
            .iter()
            .filter(|(et, pl)| {
                et == "pool_degraded"
                    && pl.get("resource_key").and_then(|v| v.as_str()) == Some("pool:default")
            })
            .count();
        assert_eq!(account_events, 1);
        assert_eq!(pool_events, 1);
        assert_eq!(notify_hits.load(Ordering::SeqCst), 2);

        coord.gdrive.reset_accounts_health(&["acc-1".to_string()]);
        let cfg = coord.db.load_config().unwrap();
        coord.evaluate_pool_recovery(&cfg).await;
        assert_eq!(notify_hits.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn test_watch_failure_non_https_and_mount_probe_lifecycle() {
        let (url, notify_hits) = spawn_notify_sink().await;
        let (coord, _dir, events) = build_test_coord(&url).await;
        let cfg = coord.db.load_config().unwrap();

        coord
            .report_watch_renewal_failure("drv-1", "Media", "403 forbidden")
            .await;
        coord
            .report_watch_renewal_failure("drv-1", "Media", "403 forbidden")
            .await;
        assert_eq!(notify_hits.load(Ordering::SeqCst), 1);

        let watch_alerts = coord.collect_watch_alerts(&[], 12);
        assert_eq!(watch_alerts.len(), 1);
        assert_eq!(watch_alerts[0].drive_id, "drv-1");
        assert_eq!(watch_alerts[0].status, "renewal_failed");

        coord.report_watch_renewal_recovered("drv-1", "Media").await;
        assert!(coord.collect_watch_alerts(&[], 12).is_empty());
        assert_eq!(notify_hits.load(Ordering::SeqCst), 2);

        let rule = CloudStatusRule {
            id: "mount-1".to_string(),
            name: "GDrive Mount".to_string(),
            enabled: true,
            sign_file: "/nonexistent/sign".to_string(),
            sign_file_url: String::new(),
        };
        coord
            .report_mount_probe_result(&cfg, &rule, Err(anyhow::anyhow!("sign file missing")))
            .await;
        coord
            .report_mount_probe_result(&cfg, &rule, Err(anyhow::anyhow!("sign file missing")))
            .await;
        assert_eq!(coord.failed_mount_probes().len(), 1);
        assert_eq!(notify_hits.load(Ordering::SeqCst), 3);

        coord.report_mount_probe_result(&cfg, &rule, Ok(())).await;
        assert!(coord.failed_mount_probes().is_empty());
        assert_eq!(notify_hits.load(Ordering::SeqCst), 4);

        let captured = events.lock().clone();
        assert_eq!(
            captured
                .iter()
                .filter(|(et, _)| et == "watch_renewal_failed")
                .count(),
            1
        );
        assert_eq!(
            captured
                .iter()
                .filter(|(et, _)| et == "mount_dropped")
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn test_ensure_task_mount_healthy_deduplicates_alerts_with_cooldown() {
        let (url, notify_hits) = spawn_notify_sink().await;
        let (coord, dir, events) = build_test_coord(&url).await;
        let allowed_dir = dir.path().join("allowed");
        std::fs::create_dir_all(&allowed_dir).unwrap();
        let coord = coord.with_allowed_local_roots(vec![allowed_dir.clone()]);

        let missing_sign = allowed_dir.join(".missing_sign");
        let mut cfg = coord.db.load_config().unwrap();
        cfg.mount_checks = vec![CloudStatusRule {
            id: "mc-drop".to_string(),
            name: "Dropped Mount".to_string(),
            enabled: true,
            sign_file: missing_sign.to_string_lossy().to_string(),
            sign_file_url: String::new(),
        }];

        let mut task = crate::models::SyncTask {
            id: "task-mount-dedup".to_string(),
            name: "Dedup Task".to_string(),
            mount_check_group_id: "mc-drop".to_string(),
            ..Default::default()
        };

        assert!(coord.ensure_task_mount_healthy(&task, &cfg).await.is_err());
        assert!(coord.ensure_task_mount_healthy(&task, &cfg).await.is_err());
        assert_eq!(
            notify_hits.load(Ordering::SeqCst),
            1,
            "repeated mount failures must send only one cooldown-gated alert"
        );
        assert_eq!(
            events
                .lock()
                .iter()
                .filter(|(et, _)| et == "mount_dropped")
                .count(),
            1
        );

        task.mount_check_group_id = "mc-missing".to_string();
        assert!(coord.ensure_task_mount_healthy(&task, &cfg).await.is_err());
        assert!(coord.ensure_task_mount_healthy(&task, &cfg).await.is_err());
        assert_eq!(
            notify_hits.load(Ordering::SeqCst),
            2,
            "missing rule guard alerts must also be cooldown-gated"
        );
    }

    #[test]
    fn test_health_monitor_exact_cooldown_boundary_and_zero_cooldown() {
        let monitor = HealthMonitor::new();
        let t0 = Instant::now();
        let cooldown = Duration::from_secs(60);

        assert_eq!(
            monitor.evaluate_transition("res:b1", true, Some("err".into()), t0, cooldown),
            HealthTransition::Triggered
        );
        assert_eq!(
            monitor.evaluate_transition(
                "res:b1",
                false,
                None,
                t0 + Duration::from_secs(1),
                cooldown
            ),
            HealthTransition::Recovered
        );
        // 1ns before cooldown expires is still suppressed.
        assert_eq!(
            monitor.evaluate_transition(
                "res:b1",
                true,
                Some("early".into()),
                t0 + cooldown - Duration::from_nanos(1),
                cooldown
            ),
            HealthTransition::SuppressedCooldown
        );
        assert_eq!(
            monitor.evaluate_transition("res:b1", false, None, t0 + cooldown, cooldown),
            HealthTransition::StayedHealthy
        );
        // Exact cooldown boundary triggers again.
        assert_eq!(
            monitor.evaluate_transition(
                "res:b1",
                true,
                Some("exact".into()),
                t0 + cooldown,
                cooldown
            ),
            HealthTransition::Triggered
        );

        // Zero cooldown triggers immediately after recovery.
        assert_eq!(
            monitor.evaluate_transition("res:zero", true, None, t0, Duration::ZERO),
            HealthTransition::Triggered
        );
        assert_eq!(
            monitor.evaluate_transition("res:zero", false, None, t0, Duration::ZERO),
            HealthTransition::Recovered
        );
        assert_eq!(
            monitor.evaluate_transition("res:zero", true, None, t0, Duration::ZERO),
            HealthTransition::Triggered
        );
    }

    #[tokio::test]
    async fn test_pool_error_queue_filters_kinds_updates_existing_at_cap_and_notifies() {
        let monitor = HealthMonitor::new();

        // Non-AuthDead / non-DailyQuota kinds are ignored.
        monitor.enqueue_pool_error(PoolErrorSignal {
            account_id: "acc-rate".to_string(),
            drive_id: "drv-1".to_string(),
            kind: PoolErrorKind::RateLimited,
            raw_err: "429".to_string(),
        });
        assert!(monitor.drain_pool_error_signals().is_empty());

        // Fill queue to MAX_PENDING_POOL_ERRORS.
        for i in 0..MAX_PENDING_POOL_ERRORS {
            monitor.enqueue_pool_error(PoolErrorSignal {
                account_id: format!("acc-{:04}", i),
                drive_id: "drv-1".to_string(),
                kind: PoolErrorKind::AuthDead,
                raw_err: format!("initial-{}", i),
            });
        }

        // Updating an existing key at capacity must succeed and overwrite raw_err,
        // while inserting a brand-new key must be dropped.
        monitor.enqueue_pool_error(PoolErrorSignal {
            account_id: "acc-0000".to_string(),
            drive_id: "drv-1".to_string(),
            kind: PoolErrorKind::AuthDead,
            raw_err: "updated-at-cap".to_string(),
        });
        monitor.enqueue_pool_error(PoolErrorSignal {
            account_id: "acc-overflow".to_string(),
            drive_id: "drv-1".to_string(),
            kind: PoolErrorKind::AuthDead,
            raw_err: "should-drop".to_string(),
        });

        let drained = monitor.drain_pool_error_signals();
        assert_eq!(drained.len(), MAX_PENDING_POOL_ERRORS);
        assert_eq!(drained[0].account_id, "acc-0000");
        assert_eq!(drained[0].raw_err, "updated-at-cap");
        assert!(!drained.iter().any(|s| s.account_id == "acc-overflow"));

        // Accepted enqueue wakes wait_pool_error_signal.
        let waiter_monitor = monitor.clone();
        let waiter = tokio::spawn(async move {
            waiter_monitor.wait_pool_error_signal().await;
        });
        monitor.enqueue_pool_error(PoolErrorSignal {
            account_id: "acc-wake".to_string(),
            drive_id: "drv-1".to_string(),
            kind: PoolErrorKind::DailyQuota,
            raw_err: "quota".to_string(),
        });
        tokio::time::timeout(Duration::from_secs(1), waiter)
            .await
            .expect("accepted pool error must wake waiter")
            .unwrap();
    }

    #[test]
    fn test_collect_watch_alerts_expiry_window_saturation_and_dedup() {
        let monitor = HealthMonitor::new();
        let now_ms: i64 = 1_700_000_000_000;
        let hour_ms: i64 = 3_600_000;

        monitor.record_watch_failure("drv-fail-snap", "FailWithSnap", "renewal_failed", "403");
        monitor.record_watch_failure("drv-fail-only", "FailOnly", "non_https_skipped", "http");

        let snapshots = vec![
            DriveWatchSnapshot {
                drive_id: "drv-fail-snap".to_string(),
                drive_name: "FailWithSnap".to_string(),
                watch_channel_id: "ch-1".to_string(),
                watch_expiration: Some(now_ms + 2 * hour_ms),
            },
            DriveWatchSnapshot {
                drive_id: "drv-no-channel".to_string(),
                drive_name: "NoChannel".to_string(),
                watch_channel_id: String::new(),
                watch_expiration: Some(now_ms - hour_ms),
            },
            DriveWatchSnapshot {
                drive_id: "drv-expired".to_string(),
                drive_name: "Expired".to_string(),
                watch_channel_id: "ch-2".to_string(),
                watch_expiration: Some(now_ms),
            },
            DriveWatchSnapshot {
                drive_id: "drv-soon".to_string(),
                drive_name: "Soon".to_string(),
                watch_channel_id: "ch-3".to_string(),
                watch_expiration: Some(now_ms + 1),
            },
            DriveWatchSnapshot {
                drive_id: "drv-healthy".to_string(),
                drive_name: "Healthy".to_string(),
                watch_channel_id: "ch-4".to_string(),
                watch_expiration: Some(now_ms + 24 * hour_ms),
            },
        ];

        let alerts = monitor.collect_watch_alerts(&snapshots, 12, now_ms);
        let ids: Vec<&str> = alerts.iter().map(|a| a.drive_id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["drv-expired", "drv-fail-only", "drv-fail-snap", "drv-soon"]
        );

        let expired = alerts.iter().find(|a| a.drive_id == "drv-expired").unwrap();
        assert_eq!(expired.status, "expired");
        assert_eq!(expired.remaining_hours, Some(0));

        let soon = alerts.iter().find(|a| a.drive_id == "drv-soon").unwrap();
        assert_eq!(soon.status, "expiring_soon");
        assert_eq!(soon.remaining_hours, Some(1));

        let fail_snap = alerts
            .iter()
            .find(|a| a.drive_id == "drv-fail-snap")
            .unwrap();
        assert_eq!(fail_snap.status, "renewal_failed");
        assert_eq!(fail_snap.remaining_hours, Some(2));
        assert_eq!(fail_snap.error.as_deref(), Some("403"));

        // warn_hours == 0 disables expiring_soon while keeping expired and failures.
        let alerts_no_warn = monitor.collect_watch_alerts(&snapshots, 0, now_ms);
        assert!(!alerts_no_warn.iter().any(|a| a.drive_id == "drv-soon"));
        assert!(alerts_no_warn.iter().any(|a| a.drive_id == "drv-expired"));

        // u64::MAX saturates warn_window_ms to i64::MAX without overflow.
        let alerts_max = monitor.collect_watch_alerts(&snapshots, u64::MAX, now_ms);
        assert!(alerts_max.iter().any(|a| a.drive_id == "drv-healthy"));
    }

    #[test]
    fn test_prune_mount_probes_retains_active_rules_only() {
        let monitor = HealthMonitor::new();
        for (id, healthy) in [("r-keep", false), ("r-drop", false), ("r-ok", true)] {
            monitor.record_mount_probe(MountProbeStatus {
                rule_id: id.to_string(),
                rule_name: id.to_string(),
                healthy,
                error: (!healthy).then(|| "missing".to_string()),
                checked_at: "2026-01-01T00:00:00Z".to_string(),
            });
        }
        assert_eq!(monitor.failed_mount_probes().len(), 2);

        let active: HashSet<String> = ["r-keep".to_string()].into_iter().collect();
        let t0 = Instant::now();
        let cooldown = Duration::from_secs(900);
        assert_eq!(
            monitor.evaluate_transition("mount:r-drop", true, Some("missing".into()), t0, cooldown),
            HealthTransition::Triggered
        );
        monitor.prune_mount_probes(&active);
        let remaining = monitor.failed_mount_probes();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].rule_id, "r-keep");
        // Pruned mount resource state must be cleared so a recreated rule can trigger immediately.
        assert_eq!(
            monitor.evaluate_transition("mount:r-drop", true, Some("missing".into()), t0, cooldown),
            HealthTransition::Triggered
        );
    }

    #[test]
    fn test_collect_watch_alerts_saturates_extreme_timestamps_without_overflow() {
        let monitor = HealthMonitor::new();
        let snapshots = vec![
            DriveWatchSnapshot {
                drive_id: "drv-max".to_string(),
                drive_name: "Max".to_string(),
                watch_channel_id: "ch-max".to_string(),
                watch_expiration: Some(i64::MAX),
            },
            DriveWatchSnapshot {
                drive_id: "drv-min".to_string(),
                drive_name: "Min".to_string(),
                watch_channel_id: "ch-min".to_string(),
                watch_expiration: Some(i64::MIN),
            },
        ];
        let alerts = monitor.collect_watch_alerts(&snapshots, u64::MAX, -1000);
        assert_eq!(alerts.len(), 2);
        let max_alert = alerts.iter().find(|a| a.drive_id == "drv-max").unwrap();
        assert_eq!(max_alert.status, "expiring_soon");
        let min_alert = alerts.iter().find(|a| a.drive_id == "drv-min").unwrap();
        assert_eq!(min_alert.status, "expired");
    }

    #[tokio::test]
    async fn test_drain_pending_pool_errors_stops_when_shutting_down() {
        let (url, notify_hits) = spawn_notify_sink().await;
        let (coord, _dir, _events) = build_test_coord(&url).await;
        let (_tx, rx) = tokio::sync::watch::channel(true);
        let coord = coord.with_shutdown_rx(rx);

        coord.health_monitor.enqueue_pool_error(PoolErrorSignal {
            account_id: "acc-sd".to_string(),
            drive_id: "drv-sd".to_string(),
            kind: PoolErrorKind::AuthDead,
            raw_err: "invalid_grant".to_string(),
        });
        coord.drain_pending_pool_errors().await;

        assert_eq!(notify_hits.load(Ordering::SeqCst), 0);
        assert_eq!(
            coord.health_monitor.drain_pool_error_signals().len(),
            1,
            "shutdown must exit before draining queued pool error signals"
        );
        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_named_pool_ratio_degradation_recovery_and_threshold_disabled() {
        use crate::models::{AccountPool, PoolScheduleStrategy};

        let (url, notify_hits) = spawn_notify_sink().await;
        let (coord, _dir, events) = build_test_coord(&url).await;

        for (id, enabled) in [("acc-a", true), ("acc-b", true), ("acc-off", false)] {
            coord
                .db
                .upsert_account(&GoogleAccount {
                    id: id.to_string(),
                    name: id.to_string(),
                    email: format!("{}@example.com", id),
                    auth_type: GoogleAuthType::OAuth,
                    client_id: String::new(),
                    client_secret: String::new(),
                    refresh_token: String::new(),
                    sa_private_key: String::new(),
                    sa_project_id: String::new(),
                    sa_token_uri: String::new(),
                    qps_limit: None,
                    oauth_scopes: String::new(),
                    enabled,
                    read_only_lock: true,
                    created_at: Utc::now(),
                })
                .await
                .unwrap();
        }
        coord
            .db
            .upsert_pool(&AccountPool {
                id: "pool-named".to_string(),
                name: "NamedPool".to_string(),
                description: String::new(),
                account_ids: vec![
                    "acc-a".to_string(),
                    "acc-b".to_string(),
                    "acc-off".to_string(),
                ],
                strategy: PoolScheduleStrategy::RoundRobin,
                max_concurrency: 4,
                cooldown_base_secs: 15,
                created_at: Utc::now(),
            })
            .await
            .unwrap();

        // 1 of 2 enabled accounts healthy -> 50% < 60% threshold triggers both account + named pool alert.
        coord.gdrive.pool().record_pool_error(
            "acc-a",
            "drv-1",
            PoolErrorKind::DailyQuota,
            15,
            "   ",
        );
        coord.drain_pending_pool_errors().await;

        let captured = events.lock().clone();
        let acc_ev = captured
            .iter()
            .find(|(et, pl)| {
                et == "pool_degraded"
                    && pl.get("resource_key").and_then(|v| v.as_str()) == Some("account:acc-a")
            })
            .expect("account pool_degraded event must be emitted");
        assert_eq!(
            acc_ev.1.get("reason").and_then(|v| v.as_str()),
            Some("daily_quota"),
            "whitespace-only raw_err must fall back to kind_label"
        );
        assert_eq!(
            acc_ev.1.get("pool_id").and_then(|v| v.as_str()),
            Some("pool-named")
        );

        let pool_ev = captured
            .iter()
            .find(|(et, pl)| {
                et == "pool_degraded"
                    && pl.get("resource_key").and_then(|v| v.as_str()) == Some("pool:pool-named")
            })
            .expect("named pool degradation event must be emitted");
        assert_eq!(
            pool_ev.1.get("total_enabled").and_then(|v| v.as_u64()),
            Some(2)
        );
        assert_eq!(
            pool_ev.1.get("healthy_count").and_then(|v| v.as_u64()),
            Some(1)
        );
        assert_eq!(notify_hits.load(Ordering::SeqCst), 2);

        // Recovery of acc-a recovers both account:acc-a and pool:pool-named.
        coord.gdrive.reset_accounts_health(&["acc-a".to_string()]);
        let cfg = coord.db.load_config().unwrap();
        coord.evaluate_pool_recovery(&cfg).await;
        assert_eq!(notify_hits.load(Ordering::SeqCst), 4);

        // Threshold <= 0.0 disables pool ratio alerts while still allowing account alert.
        let mut disabled_cfg = cfg.clone();
        disabled_cfg.health_monitor.pool_healthy_ratio_threshold = 0.0;
        coord.db.save_config(&disabled_cfg).await.unwrap();
        coord.gdrive.pool().record_pool_error(
            "acc-b",
            "drv-1",
            PoolErrorKind::AuthDead,
            15,
            "revoked",
        );
        coord.drain_pending_pool_errors().await;
        assert_eq!(
            notify_hits.load(Ordering::SeqCst),
            5,
            "threshold <= 0.0 must suppress pool ratio alert while emitting account alert"
        );

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_watch_non_https_skipped_clear_mount_guard_and_shutdown_async_notify() {
        let (url, notify_hits) = spawn_notify_sink().await;
        let (coord, _dir, _events) = build_test_coord(&url).await;
        let cfg = coord.db.load_config().unwrap();

        coord
            .report_watch_non_https_skipped("drv-empty-url", "EmptyUrl", "   ")
            .await;
        coord
            .report_watch_non_https_skipped("drv-http-url", "HttpUrl", "http://example.com")
            .await;
        let alerts = coord.collect_watch_alerts(&[], 12);
        assert_eq!(alerts.len(), 2);
        assert_eq!(alerts[0].status, "non_https_skipped");
        assert!(alerts[0]
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("未配置 HTTPS"));
        assert!(alerts[1]
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("http://example.com"));
        assert_eq!(notify_hits.load(Ordering::SeqCst), 2);

        // clear_mount_guard_config_error resets cooldown so a subsequent alert fires again.
        coord
            .report_mount_guard_config_error(&cfg, "t1", "g1", "bad rule")
            .await;
        coord
            .report_mount_guard_config_error(&cfg, "t1", "g1", "bad rule")
            .await;
        assert_eq!(notify_hits.load(Ordering::SeqCst), 3);
        coord.clear_mount_guard_config_error("t1", "g1");
        coord
            .report_mount_guard_config_error(&cfg, "t1", "g1", "bad rule")
            .await;
        assert_eq!(notify_hits.load(Ordering::SeqCst), 4);

        // notify_watch_failure_async during shutdown records the failure without spawning a notification.
        let (_tx, rx) = tokio::sync::watch::channel(true);
        let shutting_coord = coord.clone().with_shutdown_rx(rx);
        shutting_coord.notify_watch_failure_async("drv-sd", "ShutDrive", "err");
        assert!(shutting_coord
            .collect_watch_alerts(&[], 12)
            .iter()
            .any(|a| a.drive_id == "drv-sd" && a.status == "renewal_failed"));
        assert_eq!(notify_hits.load(Ordering::SeqCst), 4);

        coord.shutdown_log_writer().await;
    }

    #[test]
    fn test_health_monitor_bounds_tracked_resources() {
        let monitor = HealthMonitor::new();
        let t0 = Instant::now();
        let cooldown = Duration::from_secs(60);

        for i in 0..(MAX_TRACKED_RESOURCES + 128) {
            let key = format!("res:{:05}", i);
            monitor.evaluate_transition(&key, false, None, t0, cooldown);
        }
        assert!(monitor.inner.lock().resources.len() <= MAX_TRACKED_RESOURCES);
    }

    #[tokio::test]
    async fn test_health_monitor_redacts_secrets_and_gates_shutdown_notifications() {
        let (url, notify_hits) = spawn_notify_sink().await;
        let (coord, _dir, events) = build_test_coord(&url).await;
        let cfg = coord.db.load_config().unwrap();

        coord
            .report_watch_non_https_skipped(
                "drv-secret",
                "SecretDrive",
                "http://alice:supersecret@example.com/hook?token=tok_secret_123",
            )
            .await;
        let watch_alerts = coord.collect_watch_alerts(&[], 12);
        let secret_alert = watch_alerts
            .iter()
            .find(|a| a.drive_id == "drv-secret")
            .expect("watch alert should be recorded");
        let alert_err = secret_alert.error.as_deref().unwrap_or_default();
        assert!(!alert_err.contains("supersecret"));
        assert!(!alert_err.contains("tok_secret_123"));
        assert!(alert_err.contains("http://***@example.com"));
        assert!(alert_err.contains("token=[REDACTED]"));

        let captured = events.lock().clone();
        let watch_ev = captured
            .iter()
            .find(|(et, _)| et == "watch_renewal_failed")
            .expect("watch_renewal_failed event should be emitted");
        let ev_reason = watch_ev.1.get("reason").and_then(|v| v.as_str()).unwrap();
        assert!(!ev_reason.contains("supersecret"));
        assert!(!ev_reason.contains("tok_secret_123"));

        // Direct report calls during shutdown must update probe state without sending notifications.
        let hits_before_shutdown = notify_hits.load(Ordering::SeqCst);
        let (_tx, rx) = tokio::sync::watch::channel(true);
        let shutting = coord.clone().with_shutdown_rx(rx);
        let rule = CloudStatusRule {
            id: "mount-sd".to_string(),
            name: "ShutdownMount".to_string(),
            enabled: true,
            sign_file: String::new(),
            sign_file_url: "https://user:pass@mount.local/sign?api_key=k999".to_string(),
        };
        shutting
            .report_mount_probe_result(
                &cfg,
                &rule,
                Err(anyhow::anyhow!(
                    "failed https://user:pass@mount.local/sign?api_key=k999"
                )),
            )
            .await;
        assert_eq!(notify_hits.load(Ordering::SeqCst), hits_before_shutdown);
        let failed = shutting.failed_mount_probes();
        assert_eq!(failed.len(), 1);
        let probe_err = failed[0].error.as_deref().unwrap_or_default();
        assert!(!probe_err.contains("pass"));
        assert!(!probe_err.contains("k999"));

        coord.shutdown_log_writer().await;
    }
}
