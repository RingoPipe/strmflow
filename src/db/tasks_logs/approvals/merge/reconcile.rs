use super::paths::MergedDeletePaths;
use crate::models::{ApprovalBatchKind, CircuitBreakerMeta, PendingApprovalBatch};

pub(crate) const EMBY_DELETE_APPROVAL_REASON_PREFIX: &str = "Emby Webhook 删除同步：";

pub(super) fn is_matching_emby_delete_batch(
    existing: &PendingApprovalBatch,
    task_id: &str,
) -> bool {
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

pub(super) fn merge_emby_breaker_meta(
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

pub(super) fn finalize_merged_batch(
    primary_existing: Option<PendingApprovalBatch>,
    incoming: &PendingApprovalBatch,
    merged_paths: MergedDeletePaths,
) -> PendingApprovalBatch {
    let (merged_strms, merged_dirs, merged_metas) = merged_paths.into_parts();
    let mut to_save = match primary_existing {
        Some(mut existing) => {
            let prev_meta = existing.breaker_meta.take();
            existing.task_name = incoming.task_name.clone();
            existing.created_at = incoming.created_at;
            existing.reason = incoming.reason.clone();
            existing.breaker_meta =
                merge_emby_breaker_meta(prev_meta, incoming.breaker_meta.clone());
            existing.delete_strm_paths = merged_strms;
            existing.delete_folder_paths = merged_dirs;
            existing.delete_meta_paths = merged_metas;
            existing
        }
        None => {
            let mut fresh = incoming.clone();
            fresh.delete_strm_paths = merged_strms;
            fresh.delete_folder_paths = merged_dirs;
            fresh.delete_meta_paths = merged_metas;
            fresh
        }
    };

    let total_items = to_save
        .delete_strm_paths
        .len()
        .saturating_add(to_save.delete_folder_paths.len())
        .saturating_add(to_save.delete_meta_paths.len());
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
        to_save.reason = format!("{}（已累计 {} 项待确认删除）", incoming.reason, total_items);
    }

    to_save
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
            media_migration_items: Vec::new(),
        }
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

    #[test]
    fn finalize_merged_batch_updates_counts_baseline_and_reason() {
        let mut incoming = sample_batch(
            "t1",
            ApprovalBatchKind::DeleteCircuitBreaker,
            &format!("{}比例熔断", EMBY_DELETE_APPROVAL_REASON_PREFIX),
        );
        incoming.delete_strm_paths = vec!["/a.strm".into(), "/b.strm".into()];
        incoming.breaker_meta = Some(CircuitBreakerMeta {
            rule: "ratio".to_string(),
            source: None,
            recent_net_deletes: 3,
            total_existing_strms: 1,
            ..Default::default()
        });

        let mut acc = MergedDeletePaths::new();
        acc.push_batch(&incoming);
        let finalized = finalize_merged_batch(None, &incoming, acc);

        let meta = finalized.breaker_meta.expect("breaker_meta preserved");
        assert_eq!(meta.source.as_deref(), Some("emby_webhook"));
        assert_eq!(meta.current_net_deletes, 2);
        assert_eq!(meta.total_existing_strms, 5);
        assert!(finalized.reason.ends_with("（已累计 2 项待确认删除）"));
    }
}
