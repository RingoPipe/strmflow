use super::super::queries::DRIVE_SELECT_COLS;
use super::super::DriveMetadataUpsert;
use super::helpers::{upsert_drive_root_node, upsert_drive_row_on_tx};
use crate::db::nodes::UPSERT_GD_NODE_SQL;
use crate::db::{BlockingReadDb, BlockingWriteDb};
use crate::models::DriveRecord;
use anyhow::Result;
use rusqlite::{params, OptionalExtension, TransactionBehavior};

impl BlockingWriteDb {
    pub fn upsert_drive(&self, d: &DriveRecord) -> Result<()> {
        self.with_immediate_tx(|tx| {
            upsert_drive_row_on_tx(tx, d)?;
            tx.execute(
                UPSERT_GD_NODE_SQL,
                params![
                    d.drive_id,
                    d.drive_id,
                    "",
                    d.drive_name,
                    "application/vnd.google-apps.folder",
                    1i64,
                    0i64,
                    "",
                    0i64,
                    "",
                    "",
                    0i64
                ],
            )?;
            Ok(())
        })
    }

    /// Upserts user-supplied drive metadata without overwriting sync cursors, node counts,
    /// sync timestamps, calibration state, or watch channel columns on existing drives.
    pub fn upsert_drive_metadata(&self, input: &DriveMetadataUpsert) -> Result<DriveRecord> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let existing_name: Option<String> = tx
            .query_row(
                "SELECT drive_name FROM gd_drives WHERE drive_id = ?1",
                params![input.drive_id],
                |r| r.get(0),
            )
            .optional()?;

        tx.execute(
            "INSERT INTO gd_drives (
                drive_id, account_id, watch_account_id, pool_id, drive_name, remark, is_team_drive,
                provider_type, provider_config_json
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
            ON CONFLICT(drive_id) DO UPDATE SET
                account_id = excluded.account_id,
                watch_account_id = CASE
                    WHEN excluded.watch_account_id != '' THEN excluded.watch_account_id
                    ELSE gd_drives.watch_account_id
                END,
                pool_id = CASE
                    WHEN excluded.pool_id != '' THEN excluded.pool_id
                    ELSE gd_drives.pool_id
                END,
                drive_name = excluded.drive_name,
                remark = excluded.remark,
                is_team_drive = excluded.is_team_drive,
                provider_type = excluded.provider_type,
                provider_config_json = excluded.provider_config_json",
            params![
                input.drive_id,
                input.account_id,
                input.watch_account_id,
                input.pool_id,
                input.drive_name,
                input.remark,
                if input.is_team_drive { 1 } else { 0 },
                input.provider_type.as_str(),
                input.provider_config_json,
            ],
        )?;

        if existing_name.as_deref() != Some(input.drive_name.as_str()) {
            upsert_drive_root_node(
                &tx,
                &input.drive_id,
                &input.drive_name,
                existing_name.is_some(),
            )?;
        }

        let sql = format!(
            "SELECT {} FROM gd_drives WHERE drive_id = ?1",
            DRIVE_SELECT_COLS
        );
        let record = tx.query_row(
            &sql,
            params![input.drive_id],
            BlockingReadDb::drive_record_from_row,
        )?;
        tx.commit()?;
        Ok(record)
    }
}
