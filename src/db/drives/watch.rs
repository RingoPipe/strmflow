use super::queries::DRIVE_SELECT_COLS;
use super::{ClearWatchChannelOutcome, ClearedWatchChannel, WatchChannelCas};
use crate::db::{BlockingReadDb, BlockingWriteDb};
use anyhow::Result;
use rusqlite::{params, OptionalExtension, TransactionBehavior};

impl BlockingWriteDb {
    /// Atomically updates watch channel columns only when the persisted channel ID,
    /// resource ID, and effective watch account still match the expected prior state.
    pub fn compare_and_swap_watch_channel(&self, cas: &WatchChannelCas) -> Result<bool> {
        let conn = self.lock_writer();
        let updated = conn.execute(
            "UPDATE gd_drives
             SET watch_channel_id = ?5,
                 watch_resource_id = ?6,
                 watch_expiration = ?7
             WHERE drive_id = ?1
               AND watch_channel_id = ?2
               AND watch_resource_id = ?3
               AND CASE
                       WHEN TRIM(watch_account_id) != '' THEN TRIM(watch_account_id)
                       ELSE account_id
                   END = ?4",
            params![
                cas.drive_id,
                cas.expected_channel_id,
                cas.expected_resource_id,
                cas.expected_watch_account_id,
                cas.new_channel_id,
                cas.new_resource_id,
                cas.new_expiration,
            ],
        )?;
        Ok(updated == 1)
    }

    /// Atomically reads and clears watch channel columns inside a single write transaction,
    /// returning the cleared channel info so callers can stop it with Google after commit.
    pub fn clear_drive_watch_channel(
        &self,
        drive_id: &str,
    ) -> Result<Option<ClearWatchChannelOutcome>> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let select_sql = format!(
            "SELECT {} FROM gd_drives WHERE drive_id = ?1",
            DRIVE_SELECT_COLS
        );
        let Some(mut drive) = tx
            .query_row(
                &select_sql,
                params![drive_id],
                BlockingReadDb::drive_record_from_row,
            )
            .optional()?
        else {
            return Ok(None);
        };

        let cleared_watch =
            if !drive.watch_channel_id.is_empty() || !drive.watch_resource_id.is_empty() {
                Some(ClearedWatchChannel {
                    account_id: drive.effective_watch_account_id().to_string(),
                    channel_id: drive.watch_channel_id.clone(),
                    resource_id: drive.watch_resource_id.clone(),
                })
            } else {
                None
            };

        tx.execute(
            "UPDATE gd_drives
             SET watch_channel_id = '', watch_resource_id = '', watch_expiration = NULL
             WHERE drive_id = ?1",
            params![drive_id],
        )?;
        tx.commit()?;

        drive.watch_channel_id.clear();
        drive.watch_resource_id.clear();
        drive.watch_expiration = None;

        Ok(Some(ClearWatchChannelOutcome {
            drive,
            cleared_watch,
        }))
    }

    /// Updates only the Google Drive Push watch channel columns for a drive without touching
    /// sync cursors (`start_page_token`), `total_nodes`, sync timestamps, or concurrency fields.
    pub fn update_drive_watch_channel(
        &self,
        drive_id: &str,
        watch_channel_id: &str,
        watch_resource_id: &str,
        watch_expiration: Option<i64>,
    ) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "UPDATE gd_drives
             SET watch_channel_id = ?2, watch_resource_id = ?3, watch_expiration = ?4
             WHERE drive_id = ?1",
            params![
                drive_id,
                watch_channel_id,
                watch_resource_id,
                watch_expiration
            ],
        )?;
        Ok(())
    }
}
