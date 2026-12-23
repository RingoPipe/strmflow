use super::{CrossDriveMoveStashRecord, OverviewCounts};
use crate::db::Database;
use crate::models::{MediaActivityRecord, PendingApprovalBatch, SyncExecutionStats, SyncTask};
use anyhow::Result;
use std::collections::HashMap;

#[allow(dead_code)]
impl Database {
    pub async fn list_tasks(&self) -> Result<Vec<SyncTask>> {
        self.run_blocking(|db| db.list_tasks()).await
    }

    pub async fn get_task(&self, id: &str) -> Result<Option<SyncTask>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.get_task(&id)).await
    }

    pub async fn upsert_task(&self, task: &SyncTask) -> Result<()> {
        let task = task.clone();
        self.run_blocking_write(move |db| db.upsert_task(&task))
            .await
    }

    pub async fn delete_task(&self, id: &str) -> Result<()> {
        let id = id.to_string();
        self.run_blocking_write(move |db| db.delete_task(&id)).await
    }

    pub async fn save_pending_approval(&self, batch: &PendingApprovalBatch) -> Result<()> {
        let batch = batch.clone();
        self.run_blocking_write(move |db| db.save_pending_approval(&batch))
            .await
    }

    pub async fn save_or_merge_emby_pending_approval(
        &self,
        batch: &PendingApprovalBatch,
    ) -> Result<String> {
        let batch = batch.clone();
        self.run_blocking_write(move |db| db.save_or_merge_emby_pending_approval(&batch))
            .await
    }

    pub async fn list_pending_approvals(&self) -> Result<Vec<PendingApprovalBatch>> {
        self.run_blocking(|db| db.list_pending_approvals()).await
    }

    pub async fn get_pending_approval(&self, id: &str) -> Result<Option<PendingApprovalBatch>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.get_pending_approval(&id))
            .await
    }

    pub async fn replace_pending_approval(&self, batch: &PendingApprovalBatch) -> Result<()> {
        let batch = batch.clone();
        self.run_blocking_write(move |db| db.replace_pending_approval(&batch))
            .await
    }

    pub async fn take_pending_approval(&self, id: &str) -> Result<Option<PendingApprovalBatch>> {
        let id = id.to_string();
        self.run_blocking_write(move |db| db.take_pending_approval(&id))
            .await
    }

    pub async fn list_ignored_oversized_meta(&self, task_id: &str) -> Result<HashMap<String, i64>> {
        let task_id = task_id.to_string();
        self.run_blocking(move |db| db.list_ignored_oversized_meta(&task_id))
            .await
    }

    pub async fn record_ignored_oversized_meta(
        &self,
        task_id: &str,
        items: Vec<(String, i64)>,
    ) -> Result<()> {
        let task_id = task_id.to_string();
        self.run_blocking_write(move |db| db.record_ignored_oversized_meta(&task_id, &items))
            .await
    }

    pub async fn append_history(&self, stats: &SyncExecutionStats) -> Result<()> {
        let stats = stats.clone();
        self.run_blocking_write(move |db| db.append_history(&stats))
            .await
    }

    pub async fn count_completed_runs(&self) -> Result<(usize, usize)> {
        self.run_blocking(|db| db.count_completed_runs()).await
    }

    pub async fn get_overview_counts(&self) -> Result<OverviewCounts> {
        self.run_blocking(|db| db.get_overview_counts()).await
    }

    pub async fn list_history(&self, limit: usize) -> Result<Vec<(String, SyncExecutionStats)>> {
        self.run_blocking(move |db| db.list_history(limit)).await
    }

    pub async fn append_media_activities(&self, records: &[MediaActivityRecord]) -> Result<()> {
        let records = records.to_vec();
        self.run_blocking_write(move |db| db.append_media_activities(&records))
            .await
    }

    pub async fn list_media_activities(
        &self,
        actions: &[&str],
        limit: usize,
    ) -> Result<Vec<MediaActivityRecord>> {
        let actions: Vec<String> = actions.iter().map(|s| (*s).to_string()).collect();
        self.run_blocking(move |db| {
            let refs: Vec<&str> = actions.iter().map(String::as_str).collect();
            db.list_media_activities(&refs, limit)
        })
        .await
    }

    pub async fn count_today_media_activities(&self) -> Result<(usize, usize)> {
        self.run_blocking(|db| db.count_today_media_activities())
            .await
    }

    pub async fn sum_recent_task_deletes_at(
        &self,
        task_id: &str,
        now_epoch_secs: i64,
        window_secs: i64,
    ) -> Result<usize> {
        let task_id = task_id.to_string();
        self.run_blocking_write(move |db| {
            db.sum_recent_task_deletes_at(&task_id, now_epoch_secs, window_secs)
        })
        .await
    }

    pub async fn record_task_delete_event_at(
        &self,
        task_id: &str,
        net_deletes: usize,
        now_epoch_secs: i64,
        window_secs: i64,
    ) -> Result<()> {
        let task_id = task_id.to_string();
        self.run_blocking_write(move |db| {
            db.record_task_delete_event_at(&task_id, net_deletes, now_epoch_secs, window_secs)
        })
        .await
    }

    pub async fn insert_cross_drive_move_stash(
        &self,
        rec: CrossDriveMoveStashRecord,
    ) -> Result<()> {
        self.run_blocking_write(move |db| db.insert_cross_drive_move_stash(&rec))
            .await
    }

    pub async fn find_unclaimed_move_stash_by_file_id(
        &self,
        file_id: &str,
        now_ts: i64,
    ) -> Result<Option<CrossDriveMoveStashRecord>> {
        let file_id = file_id.to_string();
        self.run_blocking(move |db| db.find_unclaimed_move_stash_by_file_id(&file_id, now_ts))
            .await
    }

    pub async fn list_unclaimed_move_stashes(
        &self,
        now_ts: i64,
    ) -> Result<Vec<CrossDriveMoveStashRecord>> {
        self.run_blocking(move |db| db.list_unclaimed_move_stashes(now_ts))
            .await
    }

    pub async fn has_claimed_move_receipt(
        &self,
        src_drive_id: &str,
        src_task_id: &str,
        file_id: &str,
        min_ts: i64,
    ) -> Result<bool> {
        let src_drive_id = src_drive_id.to_string();
        let src_task_id = src_task_id.to_string();
        let file_id = file_id.to_string();
        self.run_blocking(move |db| {
            db.has_claimed_move_receipt(&src_drive_id, &src_task_id, &file_id, min_ts)
        })
        .await
    }

    pub async fn mark_move_stash_claimed(
        &self,
        id: &str,
        claimed_by_drive_id: &str,
        claimed_at: i64,
    ) -> Result<bool> {
        let id = id.to_string();
        let claimed_by_drive_id = claimed_by_drive_id.to_string();
        self.run_blocking_write(move |db| {
            db.mark_move_stash_claimed(&id, &claimed_by_drive_id, claimed_at)
        })
        .await
    }

    pub async fn list_expired_unclaimed_move_stashes(
        &self,
        now_ts: i64,
    ) -> Result<Vec<CrossDriveMoveStashRecord>> {
        self.run_blocking(move |db| db.list_expired_unclaimed_move_stashes(now_ts))
            .await
    }

    pub async fn delete_move_stash_by_id(&self, id: &str) -> Result<()> {
        let id = id.to_string();
        self.run_blocking_write(move |db| db.delete_move_stash_by_id(&id))
            .await
    }

    pub async fn prune_old_claimed_move_stashes(&self, before_ts: i64) -> Result<usize> {
        self.run_blocking_write(move |db| db.prune_old_claimed_move_stashes(before_ts))
            .await
    }

    pub async fn get_media_meta_cache(
        &self,
        cache_key: &str,
        now_ts: i64,
    ) -> Result<Option<crate::models::MediaMetaCacheRecord>> {
        let cache_key = cache_key.to_string();
        self.run_blocking(move |db| db.get_media_meta_cache(&cache_key, now_ts))
            .await
    }

    pub async fn upsert_media_meta_cache(
        &self,
        rec: crate::models::MediaMetaCacheRecord,
    ) -> Result<()> {
        self.run_blocking_write(move |db| db.upsert_media_meta_cache(&rec))
            .await
    }

    pub async fn prune_expired_media_meta_cache(&self, now_ts: i64) -> Result<usize> {
        self.run_blocking_write(move |db| db.prune_expired_media_meta_cache(now_ts))
            .await
    }

    pub async fn list_fresh_media_meta_cache(
        &self,
        now_ts: i64,
    ) -> Result<HashMap<String, crate::models::MediaMetaCacheRecord>> {
        self.run_blocking(move |db| db.list_fresh_media_meta_cache(now_ts))
            .await
    }

    pub async fn get_media_series_override(
        &self,
        series_key: &str,
    ) -> Result<Option<crate::models::MediaSeriesOverrideRecord>> {
        let series_key = series_key.to_string();
        self.run_blocking(move |db| db.get_media_series_override(&series_key))
            .await
    }

    pub async fn list_media_series_overrides(
        &self,
    ) -> Result<HashMap<String, crate::models::MediaSeriesOverrideRecord>> {
        self.run_blocking(|db| db.list_media_series_overrides())
            .await
    }

    pub async fn upsert_media_series_override(
        &self,
        rec: crate::models::MediaSeriesOverrideRecord,
    ) -> Result<()> {
        self.run_blocking_write(move |db| db.upsert_media_series_override(&rec))
            .await
    }

    pub async fn list_media_migration_rules(
        &self,
    ) -> Result<Vec<crate::models::MediaMigrationRule>> {
        self.run_blocking(|db| db.list_media_migration_rules())
            .await
    }

    pub async fn get_media_migration_rule(
        &self,
        id: &str,
    ) -> Result<Option<crate::models::MediaMigrationRule>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.get_media_migration_rule(&id))
            .await
    }

    pub async fn upsert_media_migration_rule(
        &self,
        rule: &crate::models::MediaMigrationRule,
    ) -> Result<()> {
        let rule = rule.clone();
        self.run_blocking_write(move |db| db.upsert_media_migration_rule(&rule))
            .await
    }

    pub async fn delete_media_migration_rule(&self, id: &str) -> Result<bool> {
        let id = id.to_string();
        self.run_blocking_write(move |db| db.delete_media_migration_rule(&id))
            .await
    }
}
