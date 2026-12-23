use super::types::{BoundedWait, EmbyBreakerScope, EmbyDeleteOutcome};
use crate::db::EMBY_DELETE_APPROVAL_REASON_PREFIX;
use crate::engine::{
    CircuitBreakerScanRequirement, SyncCoordinator, INCREMENTAL_DELETE_WINDOW_MINS,
};
use crate::metadata::{count_surviving_main_strms, count_surviving_main_strms_up_to};
use crate::models::{ApprovalBatchKind, PendingApprovalBatch};
use anyhow::Result;
use chrono::Utc;
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

impl SyncCoordinator {
    pub(in crate::engine) async fn check_emby_circuit_breaker(
        &self,
        scope: &EmbyBreakerScope,
        canonical_strm: &Path,
        blocking_fs_semaphore: &Arc<tokio::sync::Semaphore>,
    ) -> Result<Option<EmbyDeleteOutcome>> {
        if !scope.circuit_breaker_enabled {
            return Ok(None);
        }
        let recent = match self.recent_task_delete_count(&scope.task_id).await {
            Ok(count) => count,
            Err(err) => {
                self.emit_log(
                    "WARN",
                    "DeleteGuard",
                    format!(
                        "读取任务 '{}' 近期删除计数失败，已中止 Emby 删除同步: {}",
                        scope.task_name, err
                    ),
                );
                return Err(err);
            }
        };
        let effective_deletes = recent.saturating_add(1);
        let scan_req = Self::circuit_breaker_scan_requirement(
            scope.circuit_breaker_enabled,
            scope.max_delete_count,
            scope.max_delete_ratio,
            effective_deletes,
            0,
        );
        let disk_existing_strms = match scan_req {
            CircuitBreakerScanRequirement::NotNeeded => 0,
            CircuitBreakerScanRequirement::Bounded(limit) if limit.saturating_sub(recent) == 0 => 0,
            scan_req => {
                let strm_roots = Self::dedupe_and_prune_strm_roots(scope.strm_roots.clone());
                match self
                    .run_emby_blocking_with_timeout(
                        blocking_fs_semaphore,
                        self.blocking_fs_bulk_timeout(),
                        "circuit_breaker_scan_permit",
                        "circuit_breaker_scan",
                        "统计存量 STRM 数量任务异常",
                        move || match scan_req {
                            CircuitBreakerScanRequirement::NotNeeded => 0,
                            CircuitBreakerScanRequirement::Bounded(limit) => {
                                let disk_limit = limit.saturating_sub(recent);
                                let mut total = 0usize;
                                for root in &strm_roots {
                                    let remaining = disk_limit.saturating_sub(total);
                                    if remaining == 0 {
                                        break;
                                    }
                                    total = total.saturating_add(count_surviving_main_strms_up_to(
                                        root,
                                        Some(remaining),
                                    ));
                                    if total >= disk_limit {
                                        break;
                                    }
                                }
                                total
                            }
                            CircuitBreakerScanRequirement::Unbounded => strm_roots
                                .iter()
                                .map(|r| count_surviving_main_strms(r))
                                .sum::<usize>(),
                        },
                    )
                    .await?
                {
                    BoundedWait::Ready(count) => count,
                    BoundedWait::Outcome(early) => return Ok(Some(early)),
                }
            }
        };
        let total_existing_strms = disk_existing_strms.saturating_add(recent);
        let Some(mut trigger) = Self::evaluate_circuit_breaker_with_window(
            scope.circuit_breaker_enabled,
            scope.max_delete_count,
            scope.max_delete_ratio,
            1,
            recent,
            INCREMENTAL_DELETE_WINDOW_MINS,
            total_existing_strms,
        ) else {
            return Ok(None);
        };
        trigger.meta.source = Some("emby_webhook".to_string());

        let batch = PendingApprovalBatch {
            id: Uuid::new_v4().to_string(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: scope.task_id.clone(),
            task_name: scope.task_name.clone(),
            created_at: Utc::now(),
            reason: format!("{}{}", EMBY_DELETE_APPROVAL_REASON_PREFIX, trigger.message),
            breaker_meta: Some(trigger.meta),
            delete_strm_paths: vec![canonical_strm.to_string_lossy().to_string()],
            delete_folder_paths: Vec::new(),
            delete_meta_paths: Vec::new(),
            oversized_meta_items: Vec::new(),
            media_migration_items: Vec::new(),
        };
        let batch_id = self.db.save_or_merge_emby_pending_approval(&batch).await?;
        crate::metrics::record_circuit_breaker_trigger("emby_webhook", trigger.reason.as_str());
        self.emit_log("WARN", "DeleteGuard", &batch.reason);
        Ok(Some(EmbyDeleteOutcome::CircuitBreakerTriggered {
            path: canonical_strm.to_path_buf(),
            batch_id,
        }))
    }
}
