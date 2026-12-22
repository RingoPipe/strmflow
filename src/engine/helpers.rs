use super::SyncCoordinator;
use crate::db::Database;
use crate::gdrive::DriveChangeEntry;
use crate::models::*;
use crate::path_confinement::join_rel_path;
use crate::strm::*;
use anyhow::{bail, Result};
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// Disk-scan requirement for evaluating [`SyncCoordinator::should_trigger_circuit_breaker`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CircuitBreakerScanRequirement {
    /// `total_existing_strms` cannot change the circuit breaker outcome or alert message.
    NotNeeded,
    /// Counting surviving `.strm` files can stop once this many files are observed.
    Bounded(usize),
    /// A full count across all mapping roots is required for an exact trigger message or bound.
    Unbounded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CircuitBreakerReason {
    Wipeout,
    Count,
    Ratio,
}

impl CircuitBreakerReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Wipeout => "wipeout",
            Self::Count => "count",
            Self::Ratio => "ratio",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CircuitBreakerTrigger {
    pub reason: CircuitBreakerReason,
    pub message: String,
    pub meta: CircuitBreakerMeta,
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

fn is_rate_limit_or_quota_error(low: &str) -> bool {
    low.contains("ratelimitexceeded")
        || low.contains("userratelimitexceeded")
        || low.contains("dailylimitexceeded")
        || low.contains("downloadquotaexceeded")
        || low.contains("403_rate_limit")
        || low.contains("quota exceeded")
        || low.contains("rate limit")
}

fn is_permanent_http_error(low: &str) -> bool {
    if is_rate_limit_or_quota_error(low) {
        return false;
    }
    low.contains("http 403")
        || low.contains("(403")
        || low.contains("status 403")
        || low.contains("http 404")
        || low.contains("(404")
        || low.contains("status 404")
        || low.contains("http 410")
        || low.contains("(410")
        || low.contains("status 410")
        || low.contains("http 451")
        || low.contains("(451")
        || low.contains("status 451")
        || low.contains("filenotdownloadable")
        || low.contains("cannotdownloadfile")
        || low.contains("cannotdownloadabusivefile")
        || low.contains("insufficientfilepermissions")
        || low.contains("teamdrivefilenotfound")
        || low.contains("appnotauthorizedtofile")
        || low.contains("exportsizelimitexceeded")
        || low.contains("domainpolicy")
}

fn is_permanent_os_error(low: &str) -> bool {
    // ENAMETOOLONG / EINVAL / EROFS / EACCES / EPERM / ENOENT across Linux, macOS, and Windows.
    low.contains("enametoolong")
        || low.contains("file name too long")
        || low.contains("filename or extension is too long")
        || low.contains("(os error 36)")
        || low.contains("(os error 63)")
        || low.contains("(os error 206)")
        || low.contains("einval")
        || low.contains("invalid argument")
        || low.contains("filename, directory name, or volume label syntax is incorrect")
        || low.contains("the parameter is incorrect")
        || low.contains("(os error 22)")
        || low.contains("(os error 87)")
        || low.contains("(os error 123)")
        || low.contains("erofs")
        || low.contains("read-only file system")
        || low.contains("write protected")
        || low.contains("(os error 30)")
        || low.contains("(os error 19)")
        || low.contains("eacces")
        || low.contains("eperm")
        || low.contains("permission denied")
        || low.contains("operation not permitted")
        || low.contains("access is denied")
        || low.contains("(os error 13)")
        || low.contains("(os error 1)")
        || low.contains("(os error 5)")
        || low.contains("enoent")
        || low.contains("no such file or directory")
        || low.contains("cannot find the file specified")
        || low.contains("cannot find the path specified")
        || low.contains("(os error 2)")
        || low.contains("(os error 3)")
}

pub(crate) fn is_non_retryable_apply_error(err: &str) -> bool {
    let trimmed = err.trim();
    if trimmed.starts_with("元数据回传跳过：")
        || trimmed.starts_with("本地新增元数据回传跳过：")
        || trimmed.contains("unsafe relative path")
        || trimmed.contains("escapes root")
        || trimmed.contains("path traversal")
        || trimmed.contains("越界超出根目录")
        || trimmed.contains("经过无法解析的符号链接")
        || trimmed.contains("相对路径包含")
        || trimmed.contains("相对路径不能")
        || trimmed.contains("只读保护")
    {
        return true;
    }
    let low = trimmed.to_ascii_lowercase();
    is_permanent_http_error(&low) || is_permanent_os_error(&low)
}

pub(crate) fn count_retryable_apply_errors(stats: &SyncExecutionStats) -> usize {
    stats
        .errors
        .iter()
        .filter(|e| !is_non_retryable_apply_error(e))
        .count()
}

pub(crate) fn has_retryable_apply_errors(stats: &SyncExecutionStats) -> bool {
    count_retryable_apply_errors(stats) > 0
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

impl SyncCoordinator {
    pub(super) async fn ensure_task_mount_healthy(
        &self,
        task: &SyncTask,
        cfg: &AppConfig,
    ) -> Result<()> {
        let group_id = task.mount_check_group_id.trim();
        if group_id.is_empty() {
            return Ok(());
        }
        let failure_alert = match cfg.mount_checks.iter().find(|r| r.id == group_id) {
            None => Some(format!(
                "任务 '{}' 关联的掉盘检测规则 '{}' 不存在，已中止执行",
                task.name, group_id
            )),
            Some(rule) if !rule.enabled => Some(format!(
                "任务 '{}' 关联的掉盘检测 '{}' ({}) 已禁用，已中止执行",
                task.name, rule.name, group_id
            )),
            Some(rule) => {
                let policy = crate::path_confinement::MountSignFilePolicy::from_coordinator(self);
                self.dispatcher
                    .check_mount_rule_with_policy(rule, policy)
                    .await
                    .err()
                    .map(|e| {
                        format!(
                            "任务 '{}' 关联的掉盘检测 '{}' 未通过，已中止执行：{}",
                            task.name, rule.name, e
                        )
                    })
            }
        };
        if let Some(alert) = failure_alert {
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
        Ok(())
    }

    pub fn resolve_mapping_strm_root(base_strm_dir: &Path, strm_sub_dir: &str) -> PathBuf {
        let sub = strm_sub_dir.trim();
        if sub.is_empty() {
            return base_strm_dir.to_path_buf();
        }
        let sub_path = Path::new(sub);
        if sub_path.is_absolute() || crate::path_utils::is_absolute_path_str(sub) {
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

    pub(super) async fn resolve_mapping_strm_root_async(
        base_strm_dir: &Path,
        strm_sub_dir: &str,
    ) -> PathBuf {
        let sub = strm_sub_dir.trim();
        if sub.is_empty() {
            return base_strm_dir.to_path_buf();
        }
        let sub_path = Path::new(sub);
        if sub_path.is_absolute() || crate::path_utils::is_absolute_path_str(sub) {
            return sub_path.to_path_buf();
        }
        Self::join_rel_async(base_strm_dir.to_path_buf(), sub.to_string())
            .await
            .unwrap_or_else(|e| {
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

    pub(super) async fn record_downstream_media_activities(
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
            let gc_for_row = if (action == "deleted" || action == "folder_deleted") && !gc_assigned
            {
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
                media_title: if title.is_empty() {
                    fname.clone()
                } else {
                    title
                },
                episode_label: ep,
                file_name: fname,
                rel_path: rel_source.to_string(),
                file_size: ev.file_size,
                meta_gc_count: gc_for_row,
                poster_url: None,
                emby_web_url: None,
                release_summary: None,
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

    /// Determines the minimum disk-scan budget needed to preserve exact equivalence with
    /// [`Self::should_trigger_circuit_breaker`].
    pub fn circuit_breaker_scan_requirement(
        enabled: bool,
        max_delete_count: usize,
        max_delete_ratio: f64,
        planned_deletes: usize,
        planned_creates: usize,
    ) -> CircuitBreakerScanRequirement {
        if !enabled || planned_deletes == 0 {
            return CircuitBreakerScanRequirement::NotNeeded;
        }
        let net_deletes = planned_deletes.saturating_sub(planned_creates);
        if net_deletes == 0 {
            return CircuitBreakerScanRequirement::NotNeeded;
        }

        let wipeout_limit = if net_deletes >= 20 {
            match net_deletes.checked_add(1) {
                Some(limit) => Some(limit),
                None => return CircuitBreakerScanRequirement::Unbounded,
            }
        } else {
            None
        };

        // When net_deletes exceeds max_delete_count, the ratio branch is unreachable; only
        // the 20-file wipeout check can preempt the count-limit alert message.
        if net_deletes > max_delete_count {
            return match wipeout_limit {
                Some(limit) => CircuitBreakerScanRequirement::Bounded(limit),
                None => CircuitBreakerScanRequirement::NotNeeded,
            };
        }

        let mut required_limit = wipeout_limit;
        let ratio_floor = 50usize.min(max_delete_count.max(1));
        if net_deletes >= ratio_floor && !max_delete_ratio.is_nan() {
            if max_delete_ratio <= 0.0 {
                return CircuitBreakerScanRequirement::Unbounded;
            }
            if (net_deletes as f64 / 100.0) > max_delete_ratio {
                let raw = (net_deletes as f64 / max_delete_ratio).ceil();
                let max_exact_f64_int = ((1u64 << 53) as f64).min(usize::MAX as f64);
                if !raw.is_finite() || raw >= max_exact_f64_int {
                    return CircuitBreakerScanRequirement::Unbounded;
                }
                let mut ratio_safe_limit = (raw as usize).max(100);
                while (net_deletes as f64 / ratio_safe_limit as f64) > max_delete_ratio {
                    match ratio_safe_limit.checked_add(1) {
                        Some(next) => ratio_safe_limit = next,
                        None => return CircuitBreakerScanRequirement::Unbounded,
                    }
                }
                while ratio_safe_limit > 100
                    && (net_deletes as f64 / (ratio_safe_limit - 1) as f64) <= max_delete_ratio
                {
                    ratio_safe_limit -= 1;
                }
                required_limit = Some(match required_limit {
                    Some(existing) => existing.max(ratio_safe_limit),
                    None => ratio_safe_limit,
                });
            }
        }

        match required_limit {
            Some(limit) => CircuitBreakerScanRequirement::Bounded(limit),
            None => CircuitBreakerScanRequirement::NotNeeded,
        }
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
    ) -> Option<CircuitBreakerTrigger> {
        let net_deletes = planned_deletes.saturating_sub(planned_creates);
        Self::evaluate_circuit_breaker_with_window(
            enabled,
            max_delete_count,
            max_delete_ratio,
            net_deletes,
            0,
            0,
            total_existing_strms,
        )
    }

    pub fn evaluate_circuit_breaker_with_window(
        enabled: bool,
        max_delete_count: usize,
        max_delete_ratio: f64,
        current_net_deletes: usize,
        recent_net_deletes: usize,
        window_minutes: u16,
        total_existing_strms: usize,
    ) -> Option<CircuitBreakerTrigger> {
        if !enabled || current_net_deletes == 0 {
            return None;
        }
        let effective_net_deletes = current_net_deletes.saturating_add(recent_net_deletes);
        let has_window = recent_net_deletes > 0 && window_minutes > 0;
        let safe_ratio = if max_delete_ratio.is_finite() && max_delete_ratio >= 0.0 {
            max_delete_ratio
        } else {
            0.0
        };
        if total_existing_strms >= 20 && effective_net_deletes >= total_existing_strms {
            let message = if has_window {
                format!(
                    "清空保护 · {}m 累计净删 {}/{} STRM（本次 {} / 前序 {}）",
                    window_minutes,
                    effective_net_deletes,
                    total_existing_strms,
                    current_net_deletes,
                    recent_net_deletes
                )
            } else {
                format!(
                    "清空保护 · 拟清空 {}/{} 存量 STRM",
                    effective_net_deletes, total_existing_strms
                )
            };
            return Some(CircuitBreakerTrigger {
                reason: CircuitBreakerReason::Wipeout,
                message,
                meta: CircuitBreakerMeta {
                    rule: CircuitBreakerReason::Wipeout.as_str().to_string(),
                    source: None,
                    current_net_deletes,
                    recent_net_deletes,
                    window_minutes: if has_window { window_minutes } else { 0 },
                    threshold_count: max_delete_count,
                    threshold_ratio: safe_ratio,
                    total_existing_strms,
                },
            });
        }
        if effective_net_deletes > max_delete_count {
            let message = if has_window {
                format!(
                    "数量熔断 · {}m 累计净删 {}/{}（本次 {} / 前序 {}）",
                    window_minutes,
                    effective_net_deletes,
                    max_delete_count,
                    current_net_deletes,
                    recent_net_deletes
                )
            } else {
                format!(
                    "数量熔断 · 净删 {}/{} STRM",
                    effective_net_deletes, max_delete_count
                )
            };
            return Some(CircuitBreakerTrigger {
                reason: CircuitBreakerReason::Count,
                message,
                meta: CircuitBreakerMeta {
                    rule: CircuitBreakerReason::Count.as_str().to_string(),
                    source: None,
                    current_net_deletes,
                    recent_net_deletes,
                    window_minutes: if has_window { window_minutes } else { 0 },
                    threshold_count: max_delete_count,
                    threshold_ratio: safe_ratio,
                    total_existing_strms: 0,
                },
            });
        }
        let ratio_floor = 50usize.min(max_delete_count.max(1));
        if total_existing_strms >= 100 && effective_net_deletes >= ratio_floor {
            let ratio = effective_net_deletes as f64 / total_existing_strms as f64;
            if max_delete_ratio.is_finite() && ratio > safe_ratio {
                let message = if has_window {
                    format!(
                        "比例熔断 · {}m 累计净删 {}/{}（{:.1}% > {:.0}%，本次 {} / 前序 {}）",
                        window_minutes,
                        effective_net_deletes,
                        total_existing_strms,
                        ratio * 100.0,
                        safe_ratio * 100.0,
                        current_net_deletes,
                        recent_net_deletes
                    )
                } else {
                    format!(
                        "比例熔断 · 净删 {}/{}（{:.1}% > {:.0}%）",
                        effective_net_deletes,
                        total_existing_strms,
                        ratio * 100.0,
                        safe_ratio * 100.0
                    )
                };
                return Some(CircuitBreakerTrigger {
                    reason: CircuitBreakerReason::Ratio,
                    message,
                    meta: CircuitBreakerMeta {
                        rule: CircuitBreakerReason::Ratio.as_str().to_string(),
                        source: None,
                        current_net_deletes,
                        recent_net_deletes,
                        window_minutes: if has_window { window_minutes } else { 0 },
                        threshold_count: max_delete_count,
                        threshold_ratio: safe_ratio,
                        total_existing_strms,
                    },
                });
            }
        }
        None
    }

    pub(super) fn join_rel(base: &Path, rel: &str) -> Result<PathBuf> {
        join_rel_path(base, rel)
    }

    pub(super) async fn join_rel_async(base: PathBuf, rel: String) -> Result<PathBuf> {
        safe_join_under_root_async(base, rel).await
    }

    pub(super) fn format_human_bytes(bytes: i64) -> String {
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

    pub(super) fn make_conflict_rename(
        orig_name: &str,
        existing_names: &HashSet<String>,
    ) -> String {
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

    pub(super) fn resolve_path_in_map(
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

    pub(super) fn resolve_path_cached(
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

    pub(super) fn resolve_node_path_with_dir_cache(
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

    pub(super) fn is_video_filename_for_dedupe(name: &str) -> bool {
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

    pub(super) fn format_unix_ts_short(ts: i64) -> String {
        if ts <= 0 {
            return "未知时间".to_string();
        }
        chrono::DateTime::from_timestamp(ts, 0)
            .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_else(|| ts.to_string())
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
