use super::super::SyncCoordinator;
use crate::gdrive::DriveChangeEntry;
use crate::models::{
    parse_media_title_and_episode, AppConfig, CloudNode, DownstreamChangeEvent,
    MediaActivityRecord, MetaDownloadSource, StrmMode, SyncTask,
};
use anyhow::{bail, Result};
use chrono::Utc;
use std::collections::HashSet;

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

impl SyncCoordinator {
    pub(in crate::engine) async fn ensure_task_mount_healthy(
        &self,
        task: &SyncTask,
        cfg: &AppConfig,
    ) -> Result<()> {
        let group_id = task.mount_check_group_id.trim();
        if group_id.is_empty() {
            return Ok(());
        }
        match cfg.mount_checks.iter().find(|r| r.id == group_id) {
            None => {
                let alert = format!(
                    "任务 '{}' 关联的掉盘检测规则 '{}' 不存在，已中止执行",
                    task.name, group_id
                );
                self.emit_log("ERROR", "MountGuard", &alert);
                self.report_mount_guard_config_error(cfg, &task.id, group_id, &alert)
                    .await;
                bail!(alert);
            }
            Some(rule) if !rule.enabled => {
                let alert = format!(
                    "任务 '{}' 关联的掉盘检测 '{}' ({}) 已禁用，已中止执行",
                    task.name, rule.name, group_id
                );
                self.emit_log("ERROR", "MountGuard", &alert);
                self.report_mount_guard_config_error(cfg, &task.id, group_id, &alert)
                    .await;
                bail!(alert);
            }
            Some(rule) => {
                let policy = crate::path_confinement::MountSignFilePolicy::from_coordinator(self);
                let probe_res = self
                    .dispatcher
                    .check_mount_rule_with_policy(rule, policy)
                    .await;
                match probe_res {
                    Ok(_) => {
                        self.clear_mount_guard_config_error(&task.id, group_id);
                        self.report_mount_probe_result(cfg, rule, Ok(())).await;
                    }
                    Err(e) => {
                        let safe_err =
                            crate::engine::logging::redact_sensitive_text(&e.to_string());
                        let msg = format!(
                            "任务 '{}' 关联的掉盘检测 '{}' 未通过，已中止执行：{}",
                            task.name, rule.name, safe_err
                        );
                        self.emit_log("ERROR", "MountGuard", &msg);
                        self.report_mount_probe_result(cfg, rule, Err(anyhow::anyhow!(safe_err)))
                            .await;
                        bail!(msg);
                    }
                }
            }
        }
        Ok(())
    }

    pub(in crate::engine) async fn record_downstream_media_activities(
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
        if !records.is_empty() {
            let _ = self.db.append_media_activities(&records).await;
        }
    }

    pub fn coalesce_raw_changes(raw_changes: Vec<DriveChangeEntry>) -> Vec<DriveChangeEntry> {
        let mut seen: HashSet<&str> = HashSet::with_capacity(raw_changes.len());
        let mut keep = vec![false; raw_changes.len()];
        for (idx, ch) in raw_changes.iter().enumerate().rev() {
            if seen.insert(ch.file_id.as_str()) {
                keep[idx] = true;
            }
        }
        raw_changes
            .into_iter()
            .zip(keep)
            .filter_map(|(ch, keep)| keep.then_some(ch))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(file_id: &str, removed_or_trashed: bool) -> DriveChangeEntry {
        DriveChangeEntry {
            file_id: file_id.to_string(),
            removed_or_trashed,
            node: None,
        }
    }

    #[test]
    fn coalesce_raw_changes_keeps_last_occurrence_in_original_order() {
        let raw = vec![
            entry("a", false),
            entry("b", false),
            entry("a", true),
            entry("c", false),
            entry("b", true),
        ];
        let coalesced = SyncCoordinator::coalesce_raw_changes(raw);
        let summary: Vec<(&str, bool)> = coalesced
            .iter()
            .map(|e| (e.file_id.as_str(), e.removed_or_trashed))
            .collect();
        assert_eq!(summary, vec![("a", true), ("c", false), ("b", true)]);
    }

    #[test]
    fn coalesce_raw_changes_handles_empty_and_single_item() {
        assert!(SyncCoordinator::coalesce_raw_changes(Vec::new()).is_empty());
        let single = SyncCoordinator::coalesce_raw_changes(vec![entry("only", false)]);
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].file_id, "only");
    }
}
