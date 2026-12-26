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
        let entry = guard.resources.entry(key.to_string()).or_default();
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
                    .map(|exp| (exp - now_epoch_ms) / 3_600_000);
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
                let remaining_ms = exp_ms - now_epoch_ms;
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
                        remaining_hours: Some((remaining_ms + 3_599_999) / 3_600_000),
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
        if !matches!(kind, PoolErrorKind::AuthDead | PoolErrorKind::DailyQuota) {
            return;
        }
        let Ok(cfg) = self.db.load_config() else {
            return;
        };
        let cooldown = cooldown_from_config(&cfg);
        let now = Instant::now();
        let now_iso = Utc::now().to_rfc3339();
        let kind_label = kind.as_metric_label();
        let reason = if raw_err.trim().is_empty() {
            kind_label.to_string()
        } else {
            format!("{}: {}", kind_label, raw_err.trim())
        };

        let accounts = self.db.list_accounts().await.unwrap_or_default();
        let pools = self.db.list_pools().await.unwrap_or_default();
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
        if accounts.is_empty() {
            return;
        }
        let threshold = cfg.health_monitor.pool_healthy_ratio_threshold;
        if threshold <= 0.0 {
            return;
        }
        let cooldown = cooldown_from_config(cfg);
        let snapshots = self.gdrive.pool().get_account_health_snapshots(accounts);
        let status_by_id: HashMap<&str, &str> = snapshots
            .iter()
            .map(|s| (s.account_id.as_str(), s.status.as_str()))
            .collect();

        if pools.is_empty() {
            let enabled: Vec<&crate::models::GoogleAccount> =
                accounts.iter().filter(|a| a.enabled).collect();
            if enabled.is_empty() {
                return;
            }
            let healthy = enabled
                .iter()
                .filter(|a| status_by_id.get(a.id.as_str()).copied() == Some("healthy"))
                .count();
            let ratio = healthy as f64 / enabled.len() as f64;
            if ratio < threshold {
                self.trigger_pool_ratio_alert(
                    cfg,
                    PoolRatioAlert {
                        pool_id: "default",
                        pool_name: "默认账号池",
                        healthy,
                        total_enabled: enabled.len(),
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
            let member_ids: HashSet<&str> = pool.account_ids.iter().map(String::as_str).collect();
            let enabled: Vec<&crate::models::GoogleAccount> = accounts
                .iter()
                .filter(|a| a.enabled && member_ids.contains(a.id.as_str()))
                .collect();
            if enabled.is_empty() {
                continue;
            }
            let healthy = enabled
                .iter()
                .filter(|a| status_by_id.get(a.id.as_str()).copied() == Some("healthy"))
                .count();
            let ratio = healthy as f64 / enabled.len() as f64;
            if ratio < threshold {
                self.trigger_pool_ratio_alert(
                    cfg,
                    PoolRatioAlert {
                        pool_id: &pool.id,
                        pool_name: &pool.name,
                        healthy,
                        total_enabled: enabled.len(),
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
        let unhealthy_accounts = self.health_monitor.unhealthy_keys_with_prefix("account:");
        let unhealthy_pools = self.health_monitor.unhealthy_keys_with_prefix("pool:");
        if unhealthy_accounts.is_empty() && unhealthy_pools.is_empty() {
            return;
        }
        let Ok(accounts) = self.db.list_accounts().await else {
            return;
        };
        let snapshots = self.gdrive.pool().get_account_health_snapshots(&accounts);
        let status_by_id: HashMap<&str, &str> = snapshots
            .iter()
            .map(|s| (s.account_id.as_str(), s.status.as_str()))
            .collect();
        let now = Instant::now();
        let cooldown = cooldown_from_config(cfg);

        for key in unhealthy_accounts {
            let acc_id = key.trim_start_matches("account:");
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
            let pools = self.db.list_pools().await.unwrap_or_default();
            let threshold = cfg.health_monitor.pool_healthy_ratio_threshold;
            for key in unhealthy_pools {
                let pool_id = key.trim_start_matches("pool:");
                let (healthy, total_enabled) = if pool_id == "default" && pools.is_empty() {
                    let enabled: Vec<_> = accounts.iter().filter(|a| a.enabled).collect();
                    let h = enabled
                        .iter()
                        .filter(|a| status_by_id.get(a.id.as_str()).copied() == Some("healthy"))
                        .count();
                    (h, enabled.len())
                } else if let Some(pool) = pools.iter().find(|p| p.id == pool_id) {
                    let ids: HashSet<&str> = pool.account_ids.iter().map(String::as_str).collect();
                    let enabled: Vec<_> = accounts
                        .iter()
                        .filter(|a| a.enabled && ids.contains(a.id.as_str()))
                        .collect();
                    let h = enabled
                        .iter()
                        .filter(|a| status_by_id.get(a.id.as_str()).copied() == Some("healthy"))
                        .count();
                    (h, enabled.len())
                } else {
                    continue;
                };
                if total_enabled > 0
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
        let reason = if public_url.trim().is_empty() {
            "未配置 HTTPS 公网地址 (public_url)，已跳过 Watch 通道自动续期".to_string()
        } else {
            format!(
                "公网地址 '{}' 非 HTTPS，已跳过 Watch 通道自动续期",
                public_url.trim()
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
        self.health_monitor
            .record_watch_failure(drive_id, drive_name, status, reason);
        let Ok(cfg) = self.db.load_config() else {
            return;
        };
        let key = format!("watch:{}", drive_id);
        let transition = self.health_monitor.evaluate_transition(
            &key,
            true,
            Some(reason.to_string()),
            Instant::now(),
            cooldown_from_config(&cfg),
        );
        if transition == HealthTransition::Triggered {
            let body = format!(
                "网盘 '{}' ({}) Push Watch 通道续期异常：{}",
                drive_name, drive_id, reason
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
                    "reason": reason,
                    "timestamp": Utc::now().to_rfc3339(),
                    "recovered": false,
                }),
            );
        }
    }

    pub async fn report_watch_renewal_recovered(&self, drive_id: &str, drive_name: &str) {
        self.health_monitor.clear_watch_failure(drive_id);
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
                let err_msg = err.to_string();
                self.health_monitor.record_mount_probe(MountProbeStatus {
                    rule_id: rule.id.clone(),
                    rule_name: rule.name.clone(),
                    healthy: false,
                    error: Some(err_msg.clone()),
                    checked_at: now_iso.clone(),
                });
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
        let key = format!("mount_guard:{}:{}", task_id, group_id);
        if self.health_monitor.evaluate_transition(
            &key,
            true,
            Some(alert.to_string()),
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
                    alert,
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
        let now_epoch_ms = Utc::now().timestamp() * 1000;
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
}
