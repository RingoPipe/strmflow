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
        let conn = self.read_conn();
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
        let conn = self.read_conn();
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
        let conn = self.read_conn();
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

impl BlockingWriteDb {
    pub fn upsert_drive(&self, d: &DriveRecord) -> Result<()> {
        let conn = self.lock_writer();
        let mode = if d.pull_concurrency_mode == "manual" {
            "manual"
        } else {
            "auto"
        };
        conn.execute(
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
        conn.execute(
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

    pub fn delete_drive(&self, drive_id: &str) -> Result<()> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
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
        Ok(())
    }

    pub fn replace_drive_tree(&self, drive: &DriveRecord, nodes: &[CloudNode]) -> Result<()> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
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
            should_use_bulk_fts5_rebuild_for_replace(existing_drive_nodes, nodes.len(), total_nodes)
        } else {
            false
        };
        if use_bulk_fts5_rebuild {
            tx.execute_batch(DROP_GD_NODES_FTS5_TRIGGERS_SQL)?;
        }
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
        if use_bulk_fts5_rebuild {
            tx.execute_batch(GD_NODES_FTS5_TRIGGERS_SQL)?;
            tx.execute(
                "INSERT INTO gd_nodes_fts(gd_nodes_fts) VALUES('rebuild')",
                [],
            )?;
        }
        tx.commit()?;
        Ok(())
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

    pub async fn delete_drive(&self, drive_id: &str) -> Result<()> {
        let drive_id = drive_id.to_string();
        self.run_blocking_write(move |db| db.delete_drive(&drive_id))
            .await?;
        self.checkpoint_wal_best_effort("delete_drive", BULK_WAL_CHECKPOINT_TIMEOUT)
            .await;
        Ok(())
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
        let conn = db.read_conn();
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

        let conn = bdb.read_conn();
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
}
