use super::nodes::UPSERT_GD_NODE_SQL;
use super::schema::{
    should_use_bulk_fts5_rebuild_for_delete, should_use_bulk_fts5_rebuild_for_replace,
    DROP_GD_NODES_FTS5_TRIGGERS_SQL, GD_NODES_FTS5_TRIGGERS_SQL,
};
use super::{BlockingReadDb, BlockingWriteDb, Database, BULK_WAL_CHECKPOINT_TIMEOUT};
use crate::models::*;
use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension, TransactionBehavior};
#[cfg(test)]
use std::sync::atomic::Ordering;

const DRIVE_SELECT_COLS: &str = "drive_id, account_id, drive_name, is_team_drive, start_page_token,
                    watch_channel_id, watch_resource_id, watch_expiration, total_nodes,
                    last_full_sync_at, last_inc_sync_at, remark, pool_id,
                    pull_concurrency_mode, pull_concurrency, pull_calibrated_at, watch_account_id,
                    pull_stream_cap";

#[derive(Debug, Clone)]
pub struct DriveMetadataUpsert {
    pub drive_id: String,
    pub account_id: String,
    pub watch_account_id: String,
    pub pool_id: String,
    pub drive_name: String,
    pub remark: String,
    pub is_team_drive: bool,
}

#[derive(Debug, Clone, Default)]
pub struct DriveSettingsUpdate {
    pub account_id: Option<String>,
    pub watch_account_id: Option<String>,
    pub pool_id: Option<String>,
    pub pull_concurrency_mode: Option<String>,
    pub pull_concurrency: Option<usize>,
    pub pull_stream_cap: Option<usize>,
    pub drive_name: Option<String>,
    pub remark: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClearedWatchChannel {
    pub account_id: String,
    pub channel_id: String,
    pub resource_id: String,
}

#[derive(Debug, Clone)]
pub struct ClearedWatchTarget {
    pub drive_id: String,
    pub watch: ClearedWatchChannel,
    pub account: Option<GoogleAccount>,
}

#[derive(Debug, Clone)]
pub struct DriveSettingsUpdateOutcome {
    pub drive: DriveRecord,
    pub cleared_watch: Option<ClearedWatchChannel>,
    pub old_account_id: String,
    pub old_watch_account_id: String,
    pub old_drive_name: String,
}

#[derive(Debug, Clone)]
pub struct ClearWatchChannelOutcome {
    pub drive: DriveRecord,
    pub cleared_watch: Option<ClearedWatchChannel>,
}

#[derive(Debug, Clone)]
pub struct WatchChannelCas {
    pub drive_id: String,
    pub expected_channel_id: String,
    pub expected_resource_id: String,
    pub expected_watch_account_id: String,
    pub new_channel_id: String,
    pub new_resource_id: String,
    pub new_expiration: Option<i64>,
}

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

impl BlockingReadDb {
    fn drive_record_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<DriveRecord> {
        let full_s: Option<String> = r.get(9)?;
        let inc_s: Option<String> = r.get(10)?;
        let mode_s: String = r
            .get::<_, Option<String>>(13)?
            .unwrap_or_else(|| "auto".to_string());
        let conc_i: i64 = r.get::<_, Option<i64>>(14)?.unwrap_or(0);
        let cal_s: Option<String> = r.get(15)?;
        let cap_i: i64 = r.get::<_, Option<i64>>(17)?.unwrap_or(0);
        Ok(DriveRecord {
            drive_id: r.get(0)?,
            account_id: r.get(1)?,
            watch_account_id: r.get::<_, Option<String>>(16)?.unwrap_or_default(),
            pool_id: r.get::<_, Option<String>>(12)?.unwrap_or_default(),
            pull_concurrency_mode: if mode_s == "manual" {
                "manual".to_string()
            } else {
                "auto".to_string()
            },
            pull_concurrency: conc_i.max(0) as usize,
            pull_stream_cap: cap_i.max(0) as usize,
            pull_calibrated_at: cal_s
                .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
                .map(|d| d.with_timezone(&Utc)),
            drive_name: r.get(2)?,
            remark: r.get::<_, Option<String>>(11)?.unwrap_or_default(),
            is_team_drive: r.get::<_, i64>(3)? != 0,
            start_page_token: r.get(4)?,
            watch_channel_id: r.get(5)?,
            watch_resource_id: r.get(6)?,
            watch_expiration: r.get(7)?,
            total_nodes: r.get(8)?,
            last_full_sync_at: full_s
                .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
                .map(|d| d.with_timezone(&Utc)),
            last_inc_sync_at: inc_s
                .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
                .map(|d| d.with_timezone(&Utc)),
        })
    }

    pub fn list_drives(&self) -> Result<Vec<DriveRecord>> {
        #[cfg(test)]
        self.inner
            .query_stats
            .list_drives_calls
            .fetch_add(1, Ordering::Relaxed);
        let conn = self.read_conn()?;
        let sql = format!(
            "SELECT {} FROM gd_drives ORDER BY drive_name ASC",
            DRIVE_SELECT_COLS
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], Self::drive_record_from_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_drive(&self, drive_id: &str) -> Result<Option<DriveRecord>> {
        #[cfg(test)]
        self.inner
            .query_stats
            .get_drive_calls
            .fetch_add(1, Ordering::Relaxed);
        let conn = self.read_conn()?;
        let sql = format!(
            "SELECT {} FROM gd_drives WHERE drive_id = ?1",
            DRIVE_SELECT_COLS
        );
        let row = conn
            .query_row(&sql, params![drive_id], Self::drive_record_from_row)
            .optional()?;
        Ok(row)
    }

    pub fn find_drive_by_channel(&self, channel_id: &str) -> Result<Option<DriveRecord>> {
        if channel_id.is_empty() {
            return Ok(None);
        }
        let conn = self.read_conn()?;
        let sql = format!(
            "SELECT {} FROM gd_drives WHERE watch_channel_id = ?1 LIMIT 1",
            DRIVE_SELECT_COLS
        );
        let row = conn
            .query_row(&sql, params![channel_id], Self::drive_record_from_row)
            .optional()?;
        Ok(row)
    }
}

fn upsert_drive_row_on_tx(tx: &rusqlite::Transaction<'_>, d: &DriveRecord) -> rusqlite::Result<()> {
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

fn replace_drive_nodes_on_tx(
    tx: &rusqlite::Transaction<'_>,
    drive: &DriveRecord,
    nodes: &[CloudNode],
) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM gd_nodes WHERE drive_id = ?1",
        params![drive.drive_id],
    )?;
    tx.execute(
        "INSERT INTO gd_nodes (
            id, drive_id, parent_id, name, mime_type, is_dir, size,
            md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
        ) VALUES (?1, ?1, '', ?2, 'application/vnd.google-apps.folder', 1, 0, '', 0, '', '', 0)",
        params![drive.drive_id, drive.drive_name],
    )?;
    {
        let mut stmt = tx.prepare_cached(UPSERT_GD_NODE_SQL)?;
        for n in nodes {
            stmt.execute(params![
                n.id,
                n.drive_id,
                n.parent_id,
                n.name,
                n.mime_type,
                if n.is_dir { 1 } else { 0 },
                n.size,
                n.md5_checksum,
                n.modified_time,
                n.shortcut_target_id,
                n.shortcut_target_mime,
                if n.trashed { 1 } else { 0 },
            ])?;
        }
    }
    let alive_count: i64 = tx.query_row(
        "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0",
        params![drive.drive_id],
        |r| r.get(0),
    )?;
    tx.execute(
        "UPDATE gd_drives SET start_page_token = ?2, total_nodes = ?3, last_full_sync_at = ?4
         WHERE drive_id = ?1",
        params![
            drive.drive_id,
            drive.start_page_token,
            alive_count,
            Utc::now().to_rfc3339()
        ],
    )?;
    Ok(())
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

        let mut new_pull_concurrency_mode = current.pull_concurrency_mode.clone();
        let mut new_pull_concurrency = current.pull_concurrency;
        let mut clear_calibration = false;

        if let Some(ref mode_raw) = update.pull_concurrency_mode {
            let mode = mode_raw.trim().to_ascii_lowercase();
            if mode == "manual" {
                new_pull_concurrency_mode = "manual".to_string();
                if let Some(c) = update.pull_concurrency {
                    new_pull_concurrency = c.max(1);
                } else if new_pull_concurrency == 0 {
                    new_pull_concurrency = 4;
                }
            } else {
                new_pull_concurrency_mode = "auto".to_string();
                if let Some(c) = update.pull_concurrency {
                    new_pull_concurrency = c;
                    if c == 0 {
                        clear_calibration = true;
                    }
                }
            }
        } else if let Some(c) = update.pull_concurrency {
            if new_pull_concurrency_mode == "manual" {
                new_pull_concurrency = c.max(1);
            } else {
                new_pull_concurrency = c;
                if c == 0 {
                    clear_calibration = true;
                }
            }
        }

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

    pub fn delete_drive(&self, drive_id: &str) -> Result<Option<ClearedWatchTarget>> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let cleared_watch = tx
            .query_row(
                "SELECT account_id, watch_account_id, watch_channel_id, watch_resource_id
                 FROM gd_drives
                 WHERE drive_id = ?1",
                params![drive_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()?
            .and_then(|(account_id, watch_account_id, channel_id, resource_id)| {
                if channel_id.is_empty() && resource_id.is_empty() {
                    return None;
                }
                let effective_account_id = if watch_account_id.trim().is_empty() {
                    account_id
                } else {
                    watch_account_id
                };
                let account = if effective_account_id.trim().is_empty() {
                    None
                } else {
                    tx.query_row(
                        "SELECT json FROM gd_accounts WHERE id = ?1",
                        params![&effective_account_id],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()
                    .ok()
                    .flatten()
                    .and_then(|raw| {
                        super::deserialize_json_row::<GoogleAccount>(
                            "gd_accounts",
                            &effective_account_id,
                            &raw,
                        )
                    })
                };
                Some(ClearedWatchTarget {
                    drive_id: drive_id.to_string(),
                    watch: ClearedWatchChannel {
                        account_id: effective_account_id,
                        channel_id,
                        resource_id,
                    },
                    account,
                })
            });

        let task_ids: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT id FROM sync_tasks
                 WHERE json_valid(json) AND json_extract(json, '$.drive_id') = ?1",
            )?;
            let rows = stmt.query_map(params![drive_id], |r| r.get::<_, String>(0))?;
            rows.collect::<std::result::Result<Vec<_>, _>>()?
        };

        let approval_counts = if !task_ids.is_empty() {
            let mut del_task_stmt = tx.prepare("DELETE FROM sync_tasks WHERE id = ?1")?;
            let mut del_ignored_stmt =
                tx.prepare("DELETE FROM ignored_oversized_meta WHERE task_id = ?1")?;
            let mut del_events_stmt =
                tx.prepare("DELETE FROM task_delete_events WHERE task_id = ?1")?;
            let mut del_approvals_stmt = tx.prepare(
                "DELETE FROM pending_approvals
                 WHERE json_valid(json) AND json_extract(json, '$.task_id') = ?1",
            )?;
            for task_id in &task_ids {
                del_task_stmt.execute(params![task_id])?;
                del_ignored_stmt.execute(params![task_id])?;
                del_events_stmt.execute(params![task_id])?;
                del_approvals_stmt.execute(params![task_id])?;
            }
            Some(super::tasks_logs::count_pending_approvals_by_kind_on_conn(
                &tx,
            ))
        } else {
            None
        };

        let use_bulk_fts5_rebuild = if self.inner.fts5_trigram_enabled {
            let existing_drive_nodes: usize = tx
                .query_row(
                    "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1",
                    params![drive_id],
                    |r| r.get::<_, i64>(0),
                )?
                .max(0) as usize;
            let total_nodes: usize = tx
                .query_row("SELECT COUNT(*) FROM gd_nodes", [], |r| r.get::<_, i64>(0))?
                .max(0) as usize;
            should_use_bulk_fts5_rebuild_for_delete(existing_drive_nodes, total_nodes)
        } else {
            false
        };
        if use_bulk_fts5_rebuild {
            tx.execute_batch(DROP_GD_NODES_FTS5_TRIGGERS_SQL)?;
        }
        tx.execute(
            "DELETE FROM gd_nodes WHERE drive_id = ?1",
            params![drive_id],
        )?;
        tx.execute(
            "DELETE FROM gd_account_drive_roles WHERE drive_id = ?1",
            params![drive_id],
        )?;
        tx.execute(
            "DELETE FROM gd_drives WHERE drive_id = ?1",
            params![drive_id],
        )?;
        if use_bulk_fts5_rebuild {
            tx.execute_batch(GD_NODES_FTS5_TRIGGERS_SQL)?;
            tx.execute(
                "INSERT INTO gd_nodes_fts(gd_nodes_fts) VALUES('rebuild')",
                [],
            )?;
        }
        tx.commit()?;
        if let Some((delete_batches, oversized_batches)) = approval_counts {
            crate::metrics::set_pending_approval_batches(delete_batches);
            crate::metrics::set_pending_oversized_meta_batches(oversized_batches);
        }
        Ok(cleared_watch)
    }

    pub fn replace_drive_tree(&self, drive: &DriveRecord, nodes: &[CloudNode]) -> Result<()> {
        self.with_immediate_tx(|tx| {
            let use_bulk_fts5_rebuild = if self.inner.fts5_trigram_enabled {
                let existing_drive_nodes: usize = tx
                    .query_row(
                        "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1",
                        params![drive.drive_id],
                        |r| r.get::<_, i64>(0),
                    )?
                    .max(0) as usize;
                let total_nodes: usize = tx
                    .query_row("SELECT COUNT(*) FROM gd_nodes", [], |r| r.get::<_, i64>(0))?
                    .max(0) as usize;
                should_use_bulk_fts5_rebuild_for_replace(
                    existing_drive_nodes,
                    nodes.len(),
                    total_nodes,
                )
            } else {
                false
            };
            if use_bulk_fts5_rebuild {
                tx.execute_batch(DROP_GD_NODES_FTS5_TRIGGERS_SQL)?;
            }
            replace_drive_nodes_on_tx(tx, drive, nodes)?;
            if use_bulk_fts5_rebuild {
                tx.execute_batch(GD_NODES_FTS5_TRIGGERS_SQL)?;
                tx.execute(
                    "INSERT INTO gd_nodes_fts(gd_nodes_fts) VALUES('rebuild')",
                    [],
                )?;
            }
            Ok(())
        })
    }

    /// Atomically imports multiple drives, their node trees, and FTS5 index updates
    /// inside a single IMMEDIATE transaction so a failure on any drive rolls back all.
    pub fn import_drive_trees_atomic(&self, batch: &[(DriveRecord, Vec<CloudNode>)]) -> Result<()> {
        if batch.is_empty() {
            return Ok(());
        }
        self.with_immediate_tx(|tx| {
            let use_bulk_fts5_rebuild = if self.inner.fts5_trigram_enabled {
                let mut existing_drive_nodes = 0usize;
                let mut incoming_nodes = 0usize;
                for (drive, nodes) in batch {
                    let existing: usize = tx
                        .query_row(
                            "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1",
                            params![drive.drive_id],
                            |r| r.get::<_, i64>(0),
                        )?
                        .max(0) as usize;
                    existing_drive_nodes = existing_drive_nodes.saturating_add(existing);
                    incoming_nodes = incoming_nodes.saturating_add(nodes.len());
                }
                let total_nodes: usize = tx
                    .query_row("SELECT COUNT(*) FROM gd_nodes", [], |r| r.get::<_, i64>(0))?
                    .max(0) as usize;
                should_use_bulk_fts5_rebuild_for_replace(
                    existing_drive_nodes,
                    incoming_nodes,
                    total_nodes,
                )
            } else {
                false
            };
            if use_bulk_fts5_rebuild {
                tx.execute_batch(DROP_GD_NODES_FTS5_TRIGGERS_SQL)?;
            }
            for (drive, nodes) in batch {
                upsert_drive_row_on_tx(tx, drive)?;
                replace_drive_nodes_on_tx(tx, drive, nodes)?;
            }
            if use_bulk_fts5_rebuild {
                tx.execute_batch(GD_NODES_FTS5_TRIGGERS_SQL)?;
                tx.execute(
                    "INSERT INTO gd_nodes_fts(gd_nodes_fts) VALUES('rebuild')",
                    [],
                )?;
            }
            Ok(())
        })
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_helpers::*;
    use chrono::Utc;
    use tempfile::TempDir;

    #[test]
    fn test_update_drive_watch_channel_preserves_sync_cursors_and_metadata() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("partial_watch.db"))
            .unwrap()
            .blocking();

        let full_ts = DateTime::parse_from_rfc3339("2026-06-01T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let inc_ts = DateTime::parse_from_rfc3339("2026-06-01T10:15:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let cal_ts = DateTime::parse_from_rfc3339("2026-06-01T09:30:00Z")
            .unwrap()
            .with_timezone(&Utc);

        let mut drive = sample_drive("drv_watch", "WatchDrive");
        drive.start_page_token = "tok_old".to_string();
        drive.watch_channel_id = "ch_old".to_string();
        drive.watch_resource_id = "res_old".to_string();
        drive.watch_expiration = Some(1_700_000_000_000);
        drive.total_nodes = 10;
        db.upsert_drive(&drive).unwrap();

        // Simulate a concurrent sync advancing start_page_token, total_nodes, timestamps, and concurrency fields.
        let mut synced_drive = drive.clone();
        synced_drive.start_page_token = "tok_newer_999".to_string();
        synced_drive.total_nodes = 42_500;
        synced_drive.last_full_sync_at = Some(full_ts);
        synced_drive.last_inc_sync_at = Some(inc_ts);
        synced_drive.pull_concurrency_mode = "manual".to_string();
        synced_drive.pull_concurrency = 16;
        synced_drive.pull_stream_cap = 32;
        synced_drive.pull_calibrated_at = Some(cal_ts);
        db.upsert_drive(&synced_drive).unwrap();

        // Partial watch renewal update must only touch the 3 watch columns.
        db.update_drive_watch_channel("drv_watch", "ch_new", "res_new", Some(1_800_000_000_000))
            .unwrap();

        let after_renew = db.get_drive("drv_watch").unwrap().unwrap();
        assert_eq!(after_renew.watch_channel_id, "ch_new");
        assert_eq!(after_renew.watch_resource_id, "res_new");
        assert_eq!(after_renew.watch_expiration, Some(1_800_000_000_000));
        assert_eq!(after_renew.start_page_token, "tok_newer_999");
        assert_eq!(after_renew.total_nodes, 42_500);
        assert_eq!(after_renew.last_full_sync_at, Some(full_ts));
        assert_eq!(after_renew.last_inc_sync_at, Some(inc_ts));
        assert_eq!(after_renew.pull_concurrency_mode, "manual");
        assert_eq!(after_renew.pull_concurrency, 16);
        assert_eq!(after_renew.pull_stream_cap, 32);
        assert_eq!(after_renew.pull_calibrated_at, Some(cal_ts));

        // Clearing watch columns via partial update must also preserve sync state.
        db.update_drive_watch_channel("drv_watch", "", "", None)
            .unwrap();

        let after_stop = db.get_drive("drv_watch").unwrap().unwrap();
        assert!(after_stop.watch_channel_id.is_empty());
        assert!(after_stop.watch_resource_id.is_empty());
        assert_eq!(after_stop.watch_expiration, None);
        assert_eq!(after_stop.start_page_token, "tok_newer_999");
        assert_eq!(after_stop.total_nodes, 42_500);
        assert_eq!(after_stop.last_full_sync_at, Some(full_ts));
        assert_eq!(after_stop.last_inc_sync_at, Some(inc_ts));
    }

    #[test]
    fn test_get_drive_uses_primary_key_index_and_skips_list_drives() {
        let tmp = TempDir::new().unwrap();
        let db_handle = Database::open(&tmp.path().join("pk_drive.db")).unwrap();
        let db = db_handle.blocking();

        for i in 0..5 {
            db.upsert_drive(&sample_drive(
                &format!("drv_{}", i),
                &format!("Drive {}", i),
            ))
            .unwrap();
        }

        db_handle.reset_query_stats();
        let found = db.get_drive("drv_3").unwrap().expect("drv_3 must exist");
        assert_eq!(found.drive_id, "drv_3");
        assert_eq!(found.drive_name, "Drive 3");
        assert!(db.get_drive("drv_missing").unwrap().is_none());

        let qstats = db_handle.query_stats();
        assert_eq!(qstats.get_drive_calls, 2);
        assert_eq!(
            qstats.list_drives_calls, 0,
            "get_drive must not fall back to full-table list_drives()"
        );

        // Verify SQLite query planner uses primary-key SEARCH instead of full-table SCAN.
        let conn = db.read_conn().unwrap();
        let plan: String = conn
            .query_row(
                &format!(
                    "EXPLAIN QUERY PLAN SELECT {} FROM gd_drives WHERE drive_id = ?1",
                    DRIVE_SELECT_COLS
                ),
                params!["drv_3"],
                |r| r.get::<_, String>(3),
            )
            .unwrap();
        assert!(
            plan.to_uppercase().contains("SEARCH"),
            "Expected indexed SEARCH plan for get_drive, got: {}",
            plan
        );
    }

    #[test]
    fn test_get_drive_and_find_drive_by_channel_direct_select_and_index() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("drive_lookup.db")).unwrap();
        let bdb = db.blocking();

        let mut d1 = sample_drive("drv_1", "Alpha");
        d1.watch_channel_id = "ch_alpha".into();
        let mut d2 = sample_drive("drv_2", "Beta");
        d2.watch_channel_id = String::new();
        let mut d3 = sample_drive("drv_3", "Gamma");
        d3.watch_channel_id = "ch_gamma".into();
        bdb.upsert_drive(&d1).unwrap();
        bdb.upsert_drive(&d2).unwrap();
        bdb.upsert_drive(&d3).unwrap();

        let list_before = db
            .inner
            .query_stats
            .list_drives_calls
            .load(Ordering::Relaxed);
        assert_eq!(bdb.get_drive("drv_1").unwrap().unwrap().drive_name, "Alpha");
        assert!(bdb.get_drive("drv_missing").unwrap().is_none());

        assert_eq!(
            bdb.find_drive_by_channel("ch_gamma")
                .unwrap()
                .unwrap()
                .drive_id,
            "drv_3"
        );
        assert!(bdb.find_drive_by_channel("ch_missing").unwrap().is_none());
        assert!(
            bdb.find_drive_by_channel("").unwrap().is_none(),
            "empty channel_id must never match drives with empty watch_channel_id"
        );
        let list_after = db
            .inner
            .query_stats
            .list_drives_calls
            .load(Ordering::Relaxed);
        assert_eq!(
            list_before, list_after,
            "get_drive and find_drive_by_channel must not call list_drives()"
        );

        let conn = bdb.read_conn().unwrap();
        let mut stmt = conn
            .prepare(&format!(
                "EXPLAIN QUERY PLAN SELECT {} FROM gd_drives WHERE watch_channel_id = ?1 LIMIT 1",
                DRIVE_SELECT_COLS
            ))
            .unwrap();
        let plan: Vec<String> = stmt
            .query_map(params!["ch_gamma"], |r| r.get::<_, String>(3))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let plan_joined = plan.join(" | ");
        assert!(
            plan_joined.contains("USING INDEX idx_drives_watch_channel"),
            "find_drive_by_channel must use idx_drives_watch_channel; plan was: {}",
            plan_joined
        );
    }

    #[test]
    fn test_upsert_drive_metadata_and_update_drive_settings_preserve_sync_and_watch_state() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("targeted_drive_updates.db"))
            .unwrap()
            .blocking();

        let full_ts = DateTime::parse_from_rfc3339("2026-06-01T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let inc_ts = DateTime::parse_from_rfc3339("2026-06-01T10:15:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let cal_ts = DateTime::parse_from_rfc3339("2026-06-01T09:30:00Z")
            .unwrap()
            .with_timezone(&Utc);

        let inserted = db
            .upsert_drive_metadata(&DriveMetadataUpsert {
                drive_id: "drv_meta".to_string(),
                account_id: "acc1".to_string(),
                watch_account_id: "acc_watch".to_string(),
                pool_id: "pool_a".to_string(),
                drive_name: "InitialDrive".to_string(),
                remark: "initial".to_string(),
                is_team_drive: true,
            })
            .unwrap();
        assert_eq!(inserted.drive_id, "drv_meta");
        assert_eq!(inserted.drive_name, "InitialDrive");

        let root_rowid_before: i64 = db
            .read_conn()
            .unwrap()
            .query_row(
                "SELECT rowid FROM gd_nodes WHERE id = 'drv_meta'",
                [],
                |r| r.get(0),
            )
            .unwrap();

        // Simulate concurrent sync advancing cursor, node count, timestamps, calibration, and watch state.
        let mut synced = inserted.clone();
        synced.start_page_token = "tok_sync_777".to_string();
        synced.total_nodes = 12_345;
        synced.last_full_sync_at = Some(full_ts);
        synced.last_inc_sync_at = Some(inc_ts);
        synced.pull_concurrency_mode = "auto".to_string();
        synced.pull_concurrency = 12;
        synced.pull_stream_cap = 24;
        synced.pull_calibrated_at = Some(cal_ts);
        synced.watch_channel_id = "ch_live".to_string();
        synced.watch_resource_id = "res_live".to_string();
        synced.watch_expiration = Some(1_800_000_000_000);
        db.upsert_drive(&synced).unwrap();

        // Guard gd_nodes against writes when drive_name is unchanged.
        {
            let conn = db.lock_writer();
            conn.execute_batch(
                "CREATE TRIGGER fail_root_update_when_unchanged
                 BEFORE UPDATE ON gd_nodes
                 BEGIN
                     SELECT RAISE(ABORT, 'gd_nodes must not be updated when drive_name is unchanged');
                 END;",
            )
            .unwrap();
        }

        // Targeted metadata upsert with unchanged drive_name and empty watch_account_id/pool_id.
        let after_meta = db
            .upsert_drive_metadata(&DriveMetadataUpsert {
                drive_id: "drv_meta".to_string(),
                account_id: "acc1".to_string(),
                watch_account_id: String::new(),
                pool_id: String::new(),
                drive_name: "InitialDrive".to_string(),
                remark: "reimported".to_string(),
                is_team_drive: true,
            })
            .unwrap();
        assert_eq!(after_meta.remark, "reimported");
        assert_eq!(after_meta.watch_account_id, "acc_watch");
        assert_eq!(after_meta.pool_id, "pool_a");
        assert_eq!(after_meta.start_page_token, "tok_sync_777");
        assert_eq!(after_meta.total_nodes, 12_345);
        assert_eq!(after_meta.last_full_sync_at, Some(full_ts));
        assert_eq!(after_meta.last_inc_sync_at, Some(inc_ts));
        assert_eq!(after_meta.pull_calibrated_at, Some(cal_ts));
        assert_eq!(after_meta.watch_channel_id, "ch_live");
        assert_eq!(after_meta.watch_resource_id, "res_live");
        assert_eq!(after_meta.watch_expiration, Some(1_800_000_000_000));

        // Targeted settings update with unchanged drive_name and same watch account preserves sync and watch columns.
        let settings_outcome = db
            .update_drive_settings(
                "drv_meta",
                &DriveSettingsUpdate {
                    account_id: None,
                    watch_account_id: None,
                    pool_id: Some("pool_b".to_string()),
                    pull_concurrency_mode: None,
                    pull_concurrency: None,
                    pull_stream_cap: Some(64),
                    drive_name: Some("InitialDrive".to_string()),
                    remark: "edited remark".to_string(),
                },
            )
            .unwrap()
            .expect("drive must exist");
        assert!(settings_outcome.cleared_watch.is_none());
        let d = settings_outcome.drive;
        assert_eq!(d.pool_id, "pool_b");
        assert_eq!(d.pull_stream_cap, 64);
        assert_eq!(d.remark, "edited remark");
        assert_eq!(d.start_page_token, "tok_sync_777");
        assert_eq!(d.total_nodes, 12_345);
        assert_eq!(d.last_full_sync_at, Some(full_ts));
        assert_eq!(d.last_inc_sync_at, Some(inc_ts));
        assert_eq!(d.pull_calibrated_at, Some(cal_ts));
        assert_eq!(d.watch_channel_id, "ch_live");
        assert_eq!(d.watch_resource_id, "res_live");
        assert_eq!(d.watch_expiration, Some(1_800_000_000_000));

        // Drop guard trigger, rename drive, and verify root node updates in place without replacing rowid.
        {
            let conn = db.lock_writer();
            conn.execute_batch("DROP TRIGGER fail_root_update_when_unchanged;")
                .unwrap();
        }
        let renamed_outcome = db
            .update_drive_settings(
                "drv_meta",
                &DriveSettingsUpdate {
                    watch_account_id: Some("acc_watch_2".to_string()),
                    drive_name: Some("RenamedDrive".to_string()),
                    remark: "renamed".to_string(),
                    ..Default::default()
                },
            )
            .unwrap()
            .expect("drive must exist");
        assert_eq!(
            renamed_outcome.cleared_watch,
            Some(ClearedWatchChannel {
                account_id: "acc_watch".to_string(),
                channel_id: "ch_live".to_string(),
                resource_id: "res_live".to_string(),
            })
        );
        assert!(renamed_outcome.drive.watch_channel_id.is_empty());
        assert!(renamed_outcome.drive.watch_resource_id.is_empty());
        assert_eq!(renamed_outcome.drive.watch_expiration, None);
        assert_eq!(renamed_outcome.drive.start_page_token, "tok_sync_777");
        assert_eq!(renamed_outcome.drive.total_nodes, 12_345);
        assert_eq!(renamed_outcome.drive.last_full_sync_at, Some(full_ts));
        assert_eq!(renamed_outcome.drive.last_inc_sync_at, Some(inc_ts));
        assert_eq!(renamed_outcome.drive.pull_calibrated_at, Some(cal_ts));

        let (root_rowid_after, root_name_after): (i64, String) = db
            .read_conn()
            .unwrap()
            .query_row(
                "SELECT rowid, name FROM gd_nodes WHERE id = 'drv_meta'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(root_rowid_after, root_rowid_before);
        assert_eq!(root_name_after, "RenamedDrive");
    }

    #[test]
    fn test_compare_and_swap_watch_channel_matches_prior_state_and_rejects_mismatches() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("watch_cas.db"))
            .unwrap()
            .blocking();

        let mut drive = sample_drive("drv_cas", "CasDrive");
        drive.account_id = "acc_primary".to_string();
        drive.watch_account_id = String::new();
        drive.watch_channel_id = "ch_1".to_string();
        drive.watch_resource_id = "res_1".to_string();
        drive.watch_expiration = Some(1_700_000_000_000);
        db.upsert_drive(&drive).unwrap();

        // Mismatch on channel_id fails without mutating row.
        assert!(!db
            .compare_and_swap_watch_channel(&WatchChannelCas {
                drive_id: "drv_cas".to_string(),
                expected_channel_id: "ch_wrong".to_string(),
                expected_resource_id: "res_1".to_string(),
                expected_watch_account_id: "acc_primary".to_string(),
                new_channel_id: "ch_bad".to_string(),
                new_resource_id: "res_bad".to_string(),
                new_expiration: Some(1_900_000_000_000),
            })
            .unwrap());

        // Mismatch on resource_id fails without mutating row.
        assert!(!db
            .compare_and_swap_watch_channel(&WatchChannelCas {
                drive_id: "drv_cas".to_string(),
                expected_channel_id: "ch_1".to_string(),
                expected_resource_id: "res_wrong".to_string(),
                expected_watch_account_id: "acc_primary".to_string(),
                new_channel_id: "ch_bad".to_string(),
                new_resource_id: "res_bad".to_string(),
                new_expiration: Some(1_900_000_000_000),
            })
            .unwrap());

        // Mismatch on effective watch account fails without mutating row.
        assert!(!db
            .compare_and_swap_watch_channel(&WatchChannelCas {
                drive_id: "drv_cas".to_string(),
                expected_channel_id: "ch_1".to_string(),
                expected_resource_id: "res_1".to_string(),
                expected_watch_account_id: "acc_other".to_string(),
                new_channel_id: "ch_bad".to_string(),
                new_resource_id: "res_bad".to_string(),
                new_expiration: Some(1_900_000_000_000),
            })
            .unwrap());

        let unchanged = db.get_drive("drv_cas").unwrap().unwrap();
        assert_eq!(unchanged.watch_channel_id, "ch_1");
        assert_eq!(unchanged.watch_resource_id, "res_1");
        assert_eq!(unchanged.watch_expiration, Some(1_700_000_000_000));

        // Exact match with fallback account_id succeeds.
        assert!(db
            .compare_and_swap_watch_channel(&WatchChannelCas {
                drive_id: "drv_cas".to_string(),
                expected_channel_id: "ch_1".to_string(),
                expected_resource_id: "res_1".to_string(),
                expected_watch_account_id: "acc_primary".to_string(),
                new_channel_id: "ch_2".to_string(),
                new_resource_id: "res_2".to_string(),
                new_expiration: Some(1_800_000_000_000),
            })
            .unwrap());
        let updated = db.get_drive("drv_cas").unwrap().unwrap();
        assert_eq!(updated.watch_channel_id, "ch_2");
        assert_eq!(updated.watch_resource_id, "res_2");
        assert_eq!(updated.watch_expiration, Some(1_800_000_000_000));

        // Switch to dedicated watch_account_id and verify CAS requires dedicated account, not primary.
        db.update_drive_settings(
            "drv_cas",
            &DriveSettingsUpdate {
                watch_account_id: Some("acc_dedicated".to_string()),
                remark: String::new(),
                ..Default::default()
            },
        )
        .unwrap();

        assert!(!db
            .compare_and_swap_watch_channel(&WatchChannelCas {
                drive_id: "drv_cas".to_string(),
                expected_channel_id: String::new(),
                expected_resource_id: String::new(),
                expected_watch_account_id: "acc_primary".to_string(),
                new_channel_id: "ch_3".to_string(),
                new_resource_id: "res_3".to_string(),
                new_expiration: Some(1_900_000_000_000),
            })
            .unwrap());
        assert!(db
            .compare_and_swap_watch_channel(&WatchChannelCas {
                drive_id: "drv_cas".to_string(),
                expected_channel_id: String::new(),
                expected_resource_id: String::new(),
                expected_watch_account_id: "acc_dedicated".to_string(),
                new_channel_id: "ch_3".to_string(),
                new_resource_id: "res_3".to_string(),
                new_expiration: Some(1_900_000_000_000),
            })
            .unwrap());
        let final_drive = db.get_drive("drv_cas").unwrap().unwrap();
        assert_eq!(final_drive.watch_channel_id, "ch_3");
        assert_eq!(final_drive.watch_resource_id, "res_3");
        assert_eq!(final_drive.watch_expiration, Some(1_900_000_000_000));
    }

    #[test]
    fn test_import_drive_trees_atomic_rolls_back_first_drive_on_second_drive_failure() {
        for (label, node_count) in [
            ("small_trigger_fts5", 2usize),
            ("bulk_rebuild_fts5", 300usize),
        ] {
            let tmp = TempDir::new().unwrap();
            let db_handle = Database::open(&tmp.path().join(format!("{}.db", label))).unwrap();
            let db = db_handle.blocking();

            let existing = sample_drive("drv_existing", "ExistingDrive");
            db.upsert_drive(&existing).unwrap();
            db.replace_drive_tree(
                &existing,
                &[sample_node(
                    "existing_file",
                    "drv_existing",
                    "drv_existing",
                    "KeepMe.mkv",
                    false,
                )],
            )
            .unwrap();

            // Inject a deterministic SQLite failure on the second imported drive.
            {
                let writer = db_handle.lock_writer_raw();
                writer
                    .execute_batch(
                        "CREATE TRIGGER fail_second_drive_import
                         BEFORE INSERT ON gd_nodes
                         WHEN NEW.drive_id = 'drv_import_2' AND NEW.id != 'drv_import_2'
                         BEGIN
                             SELECT RAISE(ABORT, 'simulated second drive failure');
                         END;",
                    )
                    .unwrap();
            }

            let d1 = sample_drive("drv_import_1", "ImportedDriveOne");
            let d1_nodes: Vec<CloudNode> = (0..node_count)
                .map(|i| {
                    sample_node(
                        &format!("imp1_n{}", i),
                        "drv_import_1",
                        "drv_import_1",
                        &format!("RollbackTokenAlpha_{}.mkv", i),
                        false,
                    )
                })
                .collect();
            let d2 = sample_drive("drv_import_2", "ImportedDriveTwo");
            let d2_nodes = vec![sample_node(
                "imp2_n0",
                "drv_import_2",
                "drv_import_2",
                "FailingNode.mkv",
                false,
            )];

            let err = db
                .import_drive_trees_atomic(&[(d1, d1_nodes), (d2, d2_nodes)])
                .expect_err("second drive failure must abort the atomic batch import");
            assert!(
                err.to_string().contains("simulated second drive failure"),
                "unexpected error for {}: {}",
                label,
                err
            );

            assert!(
                db.get_drive("drv_import_1").unwrap().is_none(),
                "first drive must be rolled back on second drive failure ({})",
                label
            );
            assert!(
                db.get_drive("drv_import_2").unwrap().is_none(),
                "second drive must be rolled back ({})",
                label
            );
            assert!(
                db.list_all_drive_nodes("drv_import_1").unwrap().is_empty(),
                "first drive nodes must be rolled back ({})",
                label
            );
            assert_eq!(
                db.list_drives().unwrap().len(),
                1,
                "pre-existing drive must remain intact ({})",
                label
            );
            assert_eq!(
                db.list_all_drive_nodes("drv_existing").unwrap().len(),
                2,
                "pre-existing drive root and file must remain intact ({})",
                label
            );

            // Verify FTS5 triggers and index survived rollback intact.
            let rolled_back_hits = db
                .search_drive_nodes("drv_import_1", "RollbackTokenAlpha", "all", 10)
                .unwrap();
            assert!(
                rolled_back_hits.is_empty(),
                "FTS5 index must not contain rolled-back nodes ({})",
                label
            );
            let existing_hits = db
                .search_drive_nodes("drv_existing", "KeepMe", "all", 10)
                .unwrap();
            assert_eq!(
                existing_hits.len(),
                1,
                "FTS5 index must still find pre-existing nodes ({})",
                label
            );
        }
    }

    #[test]
    fn test_delete_drive_cleans_dependent_tasks_approvals_and_returns_watch_target() {
        let tmp = TempDir::new().unwrap();
        let db_handle = Database::open(&tmp.path().join("delete_drive_cleanup.db")).unwrap();
        let db = db_handle.blocking();

        let acc = GoogleAccount {
            id: "acc_watch_owner".into(),
            name: "Watch Owner".into(),
            email: "owner@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rtok".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        };
        db.upsert_account(&acc).unwrap();

        let mut drv_del = sample_drive("drv_del", "DeleteDrive");
        drv_del.account_id = "acc_watch_owner".into();
        drv_del.watch_channel_id = "ch-del-1".into();
        drv_del.watch_resource_id = "res-del-1".into();
        drv_del.watch_expiration = Some(1_900_000_000_000);
        db.upsert_drive(&drv_del).unwrap();

        let mut drv_keep = sample_drive("drv_keep", "KeepDrive");
        drv_keep.account_id = "acc_watch_owner".into();
        db.upsert_drive(&drv_keep).unwrap();

        let make_task = |id: &str, drive_id: &str| SyncTask {
            id: id.into(),
            name: format!("Task {}", id),
            enabled: true,
            drive_id: drive_id.into(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: drive_id.into(),
            local_mount_root: String::new(),
            strm_output_dir: "/tmp/strm".into(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 0,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Cloud,
            cloud_link_type: CloudLinkType::Custom,
            cloud_base_url: "https://example.com".into(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: false,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            max_meta_size_mb: 100,
            oversized_meta_approval_enabled: true,
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: String::new(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: String::new(),
        };
        let make_approval = |id: &str, task_id: &str| PendingApprovalBatch {
            id: id.into(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: task_id.into(),
            task_name: format!("Task {}", task_id),
            created_at: Utc::now(),
            reason: "delete breaker".into(),
            breaker_meta: None,
            delete_strm_paths: vec!["/tmp/strm/a.strm".into()],
            delete_folder_paths: vec![],
            delete_meta_paths: vec![],
            oversized_meta_items: Vec::new(),
        };

        db.upsert_task(&make_task("task_del_1", "drv_del")).unwrap();
        db.upsert_task(&make_task("task_del_2", "drv_del")).unwrap();
        db.upsert_task(&make_task("task_keep", "drv_keep")).unwrap();

        db.save_pending_approval(&make_approval("appr_del_1", "task_del_1"))
            .unwrap();
        db.save_pending_approval(&make_approval("appr_del_2", "task_del_2"))
            .unwrap();
        db.save_pending_approval(&make_approval("appr_keep", "task_keep"))
            .unwrap();
        db.record_ignored_oversized_meta("task_del_1", &[("big.nfo".to_string(), 1024)])
            .unwrap();
        db.record_task_delete_event_at("task_del_1", 5, 1_700_000_000, 3600)
            .unwrap();

        assert_eq!(db.get_overview_counts().unwrap().pending_approvals, 3);

        let cleared = db
            .delete_drive("drv_del")
            .unwrap()
            .expect("active watch channel metadata must be returned");
        assert_eq!(cleared.drive_id, "drv_del");
        assert_eq!(cleared.watch.account_id, "acc_watch_owner");
        assert_eq!(cleared.watch.channel_id, "ch-del-1");
        assert_eq!(cleared.watch.resource_id, "res-del-1");
        assert_eq!(
            cleared.account.as_ref().map(|a| a.id.as_str()),
            Some("acc_watch_owner")
        );

        assert!(db.get_drive("drv_del").unwrap().is_none());
        assert!(db.get_task("task_del_1").unwrap().is_none());
        assert!(db.get_task("task_del_2").unwrap().is_none());
        assert!(db.get_task("task_keep").unwrap().is_some());

        let remaining_approvals = db.list_pending_approvals().unwrap();
        assert_eq!(remaining_approvals.len(), 1);
        assert_eq!(remaining_approvals[0].id, "appr_keep");
        assert_eq!(db.get_overview_counts().unwrap().pending_approvals, 1);

        assert!(db
            .list_ignored_oversized_meta("task_del_1")
            .unwrap()
            .is_empty());
        assert_eq!(
            db.sum_recent_task_deletes_at("task_del_1", 1_700_000_010, 3600)
                .unwrap(),
            0
        );
    }
}
