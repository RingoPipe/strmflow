use super::reconcile_drive_duplicates_with_job;
use super::setup::{explicit_write_pool, load_drive_and_account, validate_write_accounts};
#[cfg(test)]
use super::{file_exec, DedupeExecutionContext};
use crate::engine::SyncCoordinator;
#[cfg(test)]
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::{DriveDedupeOptions, DriveDedupeReport};
use anyhow::Result;

impl SyncCoordinator {
    /// Spawn a background cloud deduplication / merge job for a drive.
    /// Returns `Ok(true)` if a new background job was started, or `Ok(false)` if a `drive_dedupe`
    /// job is already running on this drive. Validates drive & writable accounts synchronously.
    pub async fn spawn_reconcile_drive_duplicates(
        &self,
        drive_id: &str,
        mut opts: DriveDedupeOptions,
    ) -> Result<bool> {
        opts.dry_run = false;
        let Some(job_guard) = self.try_begin_unique_job(
            "drive_dedupe",
            drive_id,
            drive_id,
            "批量整合去重",
            "正在校验网盘与可写号池...",
        ) else {
            return Ok(false);
        };

        let (drive, acc) = load_drive_and_account(self, drive_id).await?;
        let explicit_wp = explicit_write_pool(&opts);
        let (write_accts, _, _, _) = self
            .resolve_drive_write_pool(&drive, &acc, explicit_wp, true)
            .await;
        validate_write_accounts(&acc, explicit_wp, &write_accts)?;

        let eff_write_conc = Self::resolve_cloud_write_streams(
            opts.concurrency,
            write_accts.len(),
            opts.allow_over_cap,
        );
        let init_phase = format!(
            "正在合并同名目录与清理重复文件（{} 写入流 · 载体 {} 可写号）...",
            eff_write_conc,
            write_accts.len()
        );
        self.update_job_metadata(job_guard.id(), &drive.drive_name, &init_phase);
        let coord = self.clone();
        let did = drive.drive_id.clone();
        let dname = drive.drive_name.clone();
        Ok(self.spawn_background_task(async move {
            let _guard = job_guard;
            let jid = _guard.id().to_string();
            let ctrl = _guard.control();
            if let Err(e) =
                reconcile_drive_duplicates_with_job(&coord, &did, &opts, Some((jid, ctrl)), None)
                    .await
            {
                coord.emit_log(
                    "ERROR",
                    "Dedupe",
                    format!("网盘 '{}' 批量整合失败: {}", dname, e),
                );
            }
        }))
    }

    pub async fn reconcile_drive_duplicates(
        &self,
        drive_id: &str,
        opts: &DriveDedupeOptions,
    ) -> Result<DriveDedupeReport> {
        self.reconcile_drive_duplicates_with_control(drive_id, opts, None)
            .await
    }

    pub async fn reconcile_drive_duplicates_with_control(
        &self,
        drive_id: &str,
        opts: &DriveDedupeOptions,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<DriveDedupeReport> {
        reconcile_drive_duplicates_with_job(self, drive_id, opts, None, parent_ctrl).await
    }

    #[cfg(test)]
    pub(in crate::engine) async fn execute_dedupe_on_nodes(
        &self,
        ctx: DedupeExecutionContext<'_>,
    ) -> Result<(DriveDedupeReport, Vec<RcloneRefreshHint>)> {
        file_exec::execute_dedupe_on_nodes(self, ctx).await
    }
}
