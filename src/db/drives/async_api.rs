use super::{
    ClearWatchChannelOutcome, ClearedWatchTarget, DriveMetadataUpsert, DriveSettingsUpdate,
    DriveSettingsUpdateOutcome, WatchChannelCas,
};
use crate::db::{Database, BULK_WAL_CHECKPOINT_TIMEOUT};
use crate::models::{CloudNode, DriveRecord};
use anyhow::Result;

#[allow(dead_code)]
impl Database {
    pub async fn list_drives(&self) -> Result<Vec<DriveRecord>> {
        self.run_blocking(|db| db.list_drives()).await
    }

    pub async fn get_drive(&self, drive_id: &str) -> Result<Option<DriveRecord>> {
        let drive_id = drive_id.to_string();
        self.run_blocking(move |db| db.get_drive(&drive_id)).await
    }

    pub async fn find_drive_by_channel(&self, channel_id: &str) -> Result<Option<DriveRecord>> {
        let channel_id = channel_id.to_string();
        self.run_blocking(move |db| db.find_drive_by_channel(&channel_id))
            .await
    }

    pub async fn upsert_drive(&self, d: &DriveRecord) -> Result<()> {
        let d = d.clone();
        self.run_blocking_write(move |db| db.upsert_drive(&d)).await
    }

    pub async fn upsert_drive_metadata(&self, input: DriveMetadataUpsert) -> Result<DriveRecord> {
        self.run_blocking_write(move |db| db.upsert_drive_metadata(&input))
            .await
    }

    pub async fn update_drive_settings(
        &self,
        drive_id: &str,
        update: DriveSettingsUpdate,
    ) -> Result<Option<DriveSettingsUpdateOutcome>> {
        let drive_id = drive_id.to_string();
        self.run_blocking_write(move |db| db.update_drive_settings(&drive_id, &update))
            .await
    }

    pub async fn compare_and_swap_watch_channel(&self, cas: WatchChannelCas) -> Result<bool> {
        self.run_blocking_write(move |db| db.compare_and_swap_watch_channel(&cas))
            .await
    }

    pub async fn clear_drive_watch_channel(
        &self,
        drive_id: &str,
    ) -> Result<Option<ClearWatchChannelOutcome>> {
        let drive_id = drive_id.to_string();
        self.run_blocking_write(move |db| db.clear_drive_watch_channel(&drive_id))
            .await
    }

    pub async fn save_drive_calibrated_concurrency(
        &self,
        drive_id: &str,
        concurrency: usize,
        finalized: bool,
    ) -> Result<()> {
        let drive_id = drive_id.to_string();
        self.run_blocking_write(move |db| {
            db.save_drive_calibrated_concurrency(&drive_id, concurrency, finalized)
        })
        .await
    }

    pub async fn reset_drive_calibration(&self, drive_id: &str) -> Result<()> {
        let drive_id = drive_id.to_string();
        self.run_blocking_write(move |db| db.reset_drive_calibration(&drive_id))
            .await
    }

    pub async fn update_drive_watch_channel(
        &self,
        drive_id: &str,
        watch_channel_id: &str,
        watch_resource_id: &str,
        watch_expiration: Option<i64>,
    ) -> Result<()> {
        let drive_id = drive_id.to_string();
        let watch_channel_id = watch_channel_id.to_string();
        let watch_resource_id = watch_resource_id.to_string();
        self.run_blocking_write(move |db| {
            db.update_drive_watch_channel(
                &drive_id,
                &watch_channel_id,
                &watch_resource_id,
                watch_expiration,
            )
        })
        .await
    }

    pub async fn delete_drive(&self, drive_id: &str) -> Result<Option<ClearedWatchTarget>> {
        let drive_id = drive_id.to_string();
        let cleared_watch = self
            .run_blocking_write(move |db| db.delete_drive(&drive_id))
            .await?;
        self.checkpoint_wal_best_effort("delete_drive", BULK_WAL_CHECKPOINT_TIMEOUT)
            .await;
        Ok(cleared_watch)
    }

    #[allow(dead_code)]
    pub async fn replace_drive_tree(&self, drive: &DriveRecord, nodes: &[CloudNode]) -> Result<()> {
        let drive = drive.clone();
        let nodes = nodes.to_vec();
        self.run_blocking_write(move |db| db.replace_drive_tree(&drive, &nodes))
            .await?;
        self.checkpoint_wal_best_effort("replace_drive_tree", BULK_WAL_CHECKPOINT_TIMEOUT)
            .await;
        Ok(())
    }
}
