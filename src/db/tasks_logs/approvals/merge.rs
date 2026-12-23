use super::metrics::refresh_pending_approval_metrics_on_conn;
use crate::db::BlockingWriteDb;
use crate::models::{ApprovalBatchKind, CircuitBreakerMeta, PendingApprovalBatch};
use anyhow::Result;
use rusqlite::params;
use std::collections::HashSet;

pub(crate) const EMBY_DELETE_APPROVAL_REASON_PREFIX: &str = "Emby Webhook 删除同步：";

fn append_unique_paths(target: &mut Vec<String>, seen: &mut HashSet<String>, paths: &[String]) {
    for p in paths {
        if seen.insert(p.clone()) {
            target.push(p.clone());
        }
    }
}

fn is_matching_emby_delete_batch(existing: &PendingApprovalBatch, task_id: &str) -> bool {
    existing.task_id == task_id
        && existing.kind == ApprovalBatchKind::DeleteCircuitBreaker
        && (existing
            .reason
            .starts_with(EMBY_DELETE_APPROVAL_REASON_PREFIX)
            || existing
                .breaker_meta
                .as_ref()
                .and_then(|m| m.source.as_deref())
                == Some("emby_webhook"))
}

fn merge_emby_breaker_meta(
    prev: Option<CircuitBreakerMeta>,
    incoming: Option<CircuitBreakerMeta>,
) -> Option<CircuitBreakerMeta> {
    match (prev, incoming) {
        (Some(prev), Some(mut incoming)) => {
            if incoming.source.is_none() {
                incoming.source = prev.source;
            }
            if incoming.total_existing_strms < prev.total_existing_strms {
                incoming.total_existing_strms = prev.total_existing_strms;
            }
            Some(incoming)
        }
        (None, Some(incoming)) => Some(incoming),
        (Some(prev), None) => Some(prev),
        (None, None) => None,
    }
}

impl BlockingWriteDb {
    pub fn save_or_merge_emby_pending_approval(
        &self,
        batch: &PendingApprovalBatch,
    ) -> Result<String> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction()?;
        let mut duplicate_ids: Vec<String> = Vec::new();
        let mut primary_existing: Option<PendingApprovalBatch> = None;
        let mut seen_strms: HashSet<String> = HashSet::new();
        let mut merged_strms: Vec<String> = Vec::new();
        let mut seen_dirs: HashSet<String> = HashSet::new();
        let mut merged_dirs: Vec<String> = Vec::new();
        let mut seen_metas: HashSet<String> = HashSet::new();
        let mut merged_metas: Vec<String> = Vec::new();

        {
            let mut stmt =
                tx.prepare("SELECT id, json FROM pending_approvals ORDER BY rowid DESC")?;
            let rows =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (row_id, raw) = row?;
                if let Some(existing) = crate::db::deserialize_json_row::<PendingApprovalBatch>(
                    "pending_approvals",
                    &row_id,
                    &raw,
                ) {
                    if is_matching_emby_delete_batch(&existing, &batch.task_id) {
                        append_unique_paths(
                            &mut merged_strms,
                            &mut seen_strms,
                            &existing.delete_strm_paths,
                        );
                        append_unique_paths(
                            &mut merged_dirs,
                            &mut seen_dirs,
                            &existing.delete_folder_paths,
                        );
                        append_unique_paths(
                            &mut merged_metas,
                            &mut seen_metas,
                            &existing.delete_meta_paths,
                        );
                        if primary_existing.is_none() {
                            primary_existing = Some(existing);
                        } else {
                            duplicate_ids.push(row_id);
                        }
                    }
                }
            }
        }

        append_unique_paths(&mut merged_strms, &mut seen_strms, &batch.delete_strm_paths);
        append_unique_paths(&mut merged_dirs, &mut seen_dirs, &batch.delete_folder_paths);
        append_unique_paths(&mut merged_metas, &mut seen_metas, &batch.delete_meta_paths);

        let mut to_save = match primary_existing {
            Some(mut existing) => {
                let prev_meta = existing.breaker_meta.take();
                existing.task_name = batch.task_name.clone();
                existing.created_at = batch.created_at;
                existing.reason = batch.reason.clone();
                existing.breaker_meta =
                    merge_emby_breaker_meta(prev_meta, batch.breaker_meta.clone());
                existing.delete_strm_paths = merged_strms;
                existing.delete_folder_paths = merged_dirs;
                existing.delete_meta_paths = merged_metas;
                existing
            }
            None => {
                let mut fresh = batch.clone();
                fresh.delete_strm_paths = merged_strms;
                fresh.delete_folder_paths = merged_dirs;
                fresh.delete_meta_paths = merged_metas;
                fresh
            }
        };
        let total_items = to_save.delete_strm_paths.len()
            + to_save.delete_folder_paths.len()
            + to_save.delete_meta_paths.len();
        if let Some(ref mut meta) = to_save.breaker_meta {
            if meta.source.is_none() {
                meta.source = Some("emby_webhook".to_string());
            }
            meta.current_net_deletes = total_items;
            if matches!(meta.rule.as_str(), "ratio" | "wipeout") {
                let effective = meta
                    .current_net_deletes
                    .saturating_add(meta.recent_net_deletes);
                if meta.total_existing_strms < effective {
                    meta.total_existing_strms = effective;
                }
            }
        }
        if total_items > 1 {
            to_save.reason = format!("{}（已累计 {} 项待确认删除）", batch.reason, total_items);
        }

        let s = serde_json::to_string(&to_save)?;
        for old_id in duplicate_ids {
            tx.execute(
                "DELETE FROM pending_approvals WHERE id = ?1",
                params![old_id],
            )?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO pending_approvals (id, json) VALUES (?1, ?2)",
            params![to_save.id, s],
        )?;
        tx.commit()?;
        refresh_pending_approval_metrics_on_conn(&conn);
        Ok(to_save.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn sample_batch(task_id: &str, kind: ApprovalBatchKind, reason: &str) -> PendingApprovalBatch {
        PendingApprovalBatch {
            id: "b1".to_string(),
            task_id: task_id.to_string(),
            task_name: "Task".to_string(),
            kind,
            created_at: Utc::now(),
            reason: reason.to_string(),
            breaker_meta: None,
            delete_strm_paths: Vec::new(),
            delete_folder_paths: Vec::new(),
            delete_meta_paths: Vec::new(),
            oversized_meta_items: Vec::new(),
        }
    }

    #[test]
    fn append_unique_paths_preserves_order_and_deduplicates() {
        let mut target = Vec::new();
        let mut seen = HashSet::new();
        append_unique_paths(
            &mut target,
            &mut seen,
            &["/a.strm".into(), "/b.strm".into(), "/a.strm".into()],
        );
        append_unique_paths(
            &mut target,
            &mut seen,
            &["/b.strm".into(), "/c.strm".into()],
        );
        assert_eq!(target, vec!["/a.strm", "/b.strm", "/c.strm"]);
    }

    #[test]
    fn is_matching_emby_delete_batch_checks_task_kind_and_source_or_prefix() {
        let by_prefix = sample_batch(
            "t1",
            ApprovalBatchKind::DeleteCircuitBreaker,
            &format!("{}单次删除", EMBY_DELETE_APPROVAL_REASON_PREFIX),
        );
        assert!(is_matching_emby_delete_batch(&by_prefix, "t1"));
        assert!(!is_matching_emby_delete_batch(&by_prefix, "t2"));

        let mut by_source = sample_batch("t1", ApprovalBatchKind::DeleteCircuitBreaker, "other");
        by_source.breaker_meta = Some(CircuitBreakerMeta {
            source: Some("emby_webhook".to_string()),
            ..Default::default()
        });
        assert!(is_matching_emby_delete_batch(&by_source, "t1"));

        let oversized = sample_batch(
            "t1",
            ApprovalBatchKind::OversizedMeta,
            &format!("{}单次删除", EMBY_DELETE_APPROVAL_REASON_PREFIX),
        );
        assert!(!is_matching_emby_delete_batch(&oversized, "t1"));
    }

    #[test]
    fn merge_emby_breaker_meta_preserves_source_and_higher_total_existing_strms() {
        let prev = CircuitBreakerMeta {
            rule: "ratio".to_string(),
            source: Some("emby_webhook".to_string()),
            total_existing_strms: 50,
            ..Default::default()
        };
        let incoming = CircuitBreakerMeta {
            rule: "ratio".to_string(),
            source: None,
            total_existing_strms: 20,
            ..Default::default()
        };
        let merged = merge_emby_breaker_meta(Some(prev.clone()), Some(incoming)).unwrap();
        assert_eq!(merged.source.as_deref(), Some("emby_webhook"));
        assert_eq!(merged.total_existing_strms, 50);

        assert_eq!(
            merge_emby_breaker_meta(Some(prev.clone()), None)
                .unwrap()
                .total_existing_strms,
            50
        );
        assert!(merge_emby_breaker_meta(None, None).is_none());
    }
}
