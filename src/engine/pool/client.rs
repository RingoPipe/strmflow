use super::super::SyncCoordinator;
use crate::gdrive::PoolCallCtx;
use crate::models::*;
use anyhow::Result;
use std::path::Path;

impl SyncCoordinator {
    pub async fn download_cloud_file_bytes(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
        file_id: &str,
    ) -> Result<Vec<u8>> {
        let (accts, pkey, strat, _conc, cooldown) =
            self.resolve_drive_read_pool(drive, primary_acc).await;
        self.gdrive
            .pool()
            .download_file_bytes_pooled(&accts, &pkey, strat, cooldown, &drive.drive_id, file_id)
            .await
    }

    pub async fn download_cloud_file_to_path(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
        file_id: &str,
        target: &Path,
    ) -> Result<u64> {
        let (accts, pkey, strat, _conc, cooldown) =
            self.resolve_drive_read_pool(drive, primary_acc).await;
        self.gdrive
            .pool()
            .download_file_to_path_pooled(
                PoolCallCtx {
                    candidates: &accts,
                    pool_key: &pkey,
                    strategy: strat,
                    cooldown_base_secs: cooldown,
                },
                &drive.drive_id,
                file_id,
                target,
            )
            .await
    }

    pub async fn download_cloud_file_stream(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
        file_id: &str,
    ) -> Result<reqwest::Response> {
        self.download_cloud_file_stream_range(drive, primary_acc, file_id, None)
            .await
    }

    pub async fn download_cloud_file_stream_range(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
        file_id: &str,
        range_header: Option<&str>,
    ) -> Result<reqwest::Response> {
        let (accts, pkey, strat, _conc, cooldown) =
            self.resolve_drive_read_pool(drive, primary_acc).await;
        self.gdrive
            .pool()
            .download_file_stream_pooled_range(
                PoolCallCtx {
                    candidates: &accts,
                    pool_key: &pkey,
                    strategy: strat,
                    cooldown_base_secs: cooldown,
                },
                &drive.drive_id,
                file_id,
                range_header,
            )
            .await
    }

    pub async fn list_live_folder_children_for_drive(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
        folder_id: &str,
    ) -> Result<Vec<CloudNode>> {
        let (accts, pkey, strat, _conc, cooldown) =
            self.resolve_drive_read_pool(drive, primary_acc).await;
        self.gdrive
            .pool()
            .list_live_folder_children_pooled(
                PoolCallCtx {
                    candidates: &accts,
                    pool_key: &pkey,
                    strategy: strat,
                    cooldown_base_secs: cooldown,
                },
                &drive.drive_id,
                drive.is_team_drive,
                folder_id,
            )
            .await
    }
}
