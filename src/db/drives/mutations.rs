use super::queries::DRIVE_SELECT_COLS;
use super::{
    ClearedWatchChannel, DriveMetadataUpsert, DriveSettingsUpdate, DriveSettingsUpdateOutcome,
};
use crate::db::nodes::UPSERT_GD_NODE_SQL;
use crate::db::{BlockingReadDb, BlockingWriteDb};
use crate::models::DriveRecord;
use anyhow::Result;
use chrono::Utc;
use rusqlite::{params, OptionalExtension, TransactionBehavior};

fn upsert_drive_root_node(
    tx: &rusqlite::Transaction<'_>,
    drive_id: &str,
    drive_name: &str,
    existing_drive: bool,
) -> rusqlite::Result<()> {
    if existing_drive {
        let updated = tx.execute(
            "UPDATE gd_nodes SET name = ?2 WHERE id = ?1 AND drive_id = ?1",
            params![drive_id, drive_name],
        )?;
        if updated > 0 {
            return Ok(());
        }
    }
    tx.execute(
        UPSERT_GD_NODE_SQL,
        params![
            drive_id,
            drive_id,
            "",
            drive_name,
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
}

pub(super) fn upsert_drive_row_on_tx(
    tx: &rusqlite::Transaction<'_>,
    d: &DriveRecord,
) -> rusqlite::Result<()> {
    let mode = if d.pull_concurrency_mode == "manual" {
        "manual"
    } else {
        "auto"
    };
    tx.execute(
        "INSERT OR REPLACE INTO gd_drives (
            drive_id, account_id, drive_name, is_team_drive, start_page_token,
            watch_channel_id, watch_resource_id, watch_expiration, total_nodes,
            last_full_sync_at, last_inc_sync_at, remark, pool_id,
            pull_concurrency_mode, pull_concurrency, pull_calibrated_at, watch_account_id,
            pull_stream_cap
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
        params![
            d.drive_id,
            d.account_id,
            d.drive_name,
            if d.is_team_drive { 1 } else { 0 },
            d.start_page_token,
            d.watch_channel_id,
            d.watch_resource_id,
            d.watch_expiration,
            d.total_nodes,
            d.last_full_sync_at.map(|t| t.to_rfc3339()),
            d.last_inc_sync_at.map(|t| t.to_rfc3339()),
            d.remark,
            d.pool_id,
            mode,
            d.pull_concurrency as i64,
            d.pull_calibrated_at.map(|t| t.to_rfc3339()),
            d.watch_account_id,
            d.pull_stream_cap as i64,
        ],
    )?;
    Ok(())
}

fn resolve_pull_concurrency_update(
    current: &DriveRecord,
    update: &DriveSettingsUpdate,
) -> (String, usize, bool) {
    let mut mode = current.pull_concurrency_mode.clone();
    let mut concurrency = current.pull_concurrency;
    let mut clear_calibration = false;

    if let Some(ref mode_raw) = update.pull_concurrency_mode {
        if mode_raw.trim().eq_ignore_ascii_case("manual") {
            mode = "manual".to_string();
            if let Some(c) = update.pull_concurrency {
                concurrency = c.max(1);
            } else if concurrency == 0 {
                concurrency = 4;
            }
        } else {
            mode = "auto".to_string();
            if let Some(c) = update.pull_concurrency {
                concurrency = c;
                if c == 0 {
                    clear_calibration = true;
                }
            }
        }
    } else if let Some(c) = update.pull_concurrency {
        if mode == "manual" {
            concurrency = c.max(1);
        } else {
            concurrency = c;
            if c == 0 {
                clear_calibration = true;
            }
        }
    }

    (mode, concurrency, clear_calibration)
}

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
                drive_id, account_id, watch_account_id, pool_id, drive_name, remark, is_team_drive
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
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
                is_team_drive = excluded.is_team_drive",
            params![
                input.drive_id,
                input.account_id,
                input.watch_account_id,
                input.pool_id,
                input.drive_name,
                input.remark,
                if input.is_team_drive { 1 } else { 0 },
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

    /// Updates only user-editable drive settings inside a single write transaction.
    /// If the effective watch account changes while a watch channel is active, clears the
    /// watch columns atomically and returns the prior watch channel details so the caller
    /// can stop it with Google after the transaction commits.
    pub fn update_drive_settings(
        &self,
        drive_id: &str,
        update: &DriveSettingsUpdate,
    ) -> Result<Option<DriveSettingsUpdateOutcome>> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let select_sql = format!(
            "SELECT {} FROM gd_drives WHERE drive_id = ?1",
            DRIVE_SELECT_COLS
        );
        let Some(current) = tx
            .query_row(
                &select_sql,
                params![drive_id],
                BlockingReadDb::drive_record_from_row,
            )
            .optional()?
        else {
            return Ok(None);
        };

        let old_account_id = current.account_id.clone();
        let old_watch_account_id = current.watch_account_id.clone();
        let old_drive_name = current.drive_name.clone();
        let old_eff_watch_id = current.effective_watch_account_id().to_string();

        let new_account_id = update
            .account_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| current.account_id.clone());

        let new_watch_account_id = update
            .watch_account_id
            .as_deref()
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| current.watch_account_id.clone());

        let new_pool_id = update
            .pool_id
            .as_deref()
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| current.pool_id.clone());

        let (new_pull_concurrency_mode, new_pull_concurrency, clear_calibration) =
            resolve_pull_concurrency_update(&current, update);

        let new_pull_stream_cap = update
            .pull_stream_cap
            .map(|cap| cap.min(512))
            .unwrap_or(current.pull_stream_cap);

        let new_drive_name = update
            .drive_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| current.drive_name.clone());

        let new_remark = update.remark.trim().to_string();

        let new_eff_watch_id = if !new_watch_account_id.is_empty() {
            new_watch_account_id.as_str()
        } else {
            new_account_id.as_str()
        };
        let clear_watch =
            new_eff_watch_id != old_eff_watch_id && !current.watch_channel_id.is_empty();
        let cleared_watch = if clear_watch {
            Some(ClearedWatchChannel {
                account_id: old_eff_watch_id,
                channel_id: current.watch_channel_id.clone(),
                resource_id: current.watch_resource_id.clone(),
            })
        } else {
            None
        };

        tx.execute(
            "UPDATE gd_drives
             SET account_id = ?2,
                 watch_account_id = ?3,
                 pool_id = ?4,
                 pull_concurrency_mode = ?5,
                 pull_concurrency = ?6,
                 pull_stream_cap = ?7,
                 pull_calibrated_at = CASE WHEN ?8 != 0 THEN NULL ELSE pull_calibrated_at END,
                 drive_name = ?9,
                 remark = ?10,
                 watch_channel_id = CASE WHEN ?11 != 0 THEN '' ELSE watch_channel_id END,
                 watch_resource_id = CASE WHEN ?11 != 0 THEN '' ELSE watch_resource_id END,
                 watch_expiration = CASE WHEN ?11 != 0 THEN NULL ELSE watch_expiration END
             WHERE drive_id = ?1",
            params![
                drive_id,
                new_account_id,
                new_watch_account_id,
                new_pool_id,
                new_pull_concurrency_mode,
                new_pull_concurrency as i64,
                new_pull_stream_cap as i64,
                if clear_calibration { 1i64 } else { 0i64 },
                new_drive_name,
                new_remark,
                if clear_watch { 1i64 } else { 0i64 },
            ],
        )?;

        if new_drive_name != old_drive_name {
            upsert_drive_root_node(&tx, drive_id, &new_drive_name, true)?;
        }

        let updated_drive = tx.query_row(
            &select_sql,
            params![drive_id],
            BlockingReadDb::drive_record_from_row,
        )?;
        tx.commit()?;

        Ok(Some(DriveSettingsUpdateOutcome {
            drive: updated_drive,
            cleared_watch,
            old_account_id,
            old_watch_account_id,
            old_drive_name,
        }))
    }

    /// Saves the auto-calibrated stream count for a drive ONLY when its mode is `"auto"`.
    /// When `finalized == true`, stamps `pull_calibrated_at` (locked); when `false`, leaves
    /// `pull_calibrated_at` NULL so normal pulls use the baseline while UI offers "Continue probing".
    pub fn save_drive_calibrated_concurrency(
        &self,
        drive_id: &str,
        concurrency: usize,
        finalized: bool,
    ) -> Result<()> {
        let conn = self.lock_writer();
        let cal_ts: Option<String> = if finalized {
            Some(Utc::now().to_rfc3339())
        } else {
            None
        };
        conn.execute(
            "UPDATE gd_drives
             SET pull_concurrency = ?2, pull_calibrated_at = ?3
             WHERE drive_id = ?1 AND pull_concurrency_mode != 'manual'",
            params![drive_id, concurrency.max(1) as i64, cal_ts],
        )?;
        Ok(())
    }

    /// Clears a drive's locked calibration so the next full-tree pull runs ramp-up calibration again.
    pub fn reset_drive_calibration(&self, drive_id: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "UPDATE gd_drives
             SET pull_concurrency_mode = 'auto', pull_concurrency = 0, pull_calibrated_at = NULL
             WHERE drive_id = ?1",
            params![drive_id],
        )?;
        Ok(())
    }
}
