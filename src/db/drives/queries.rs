use crate::db::BlockingReadDb;
use crate::models::{CloudProviderType, DriveRecord};
use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension};
#[cfg(test)]
use std::sync::atomic::Ordering;

pub(super) const DRIVE_SELECT_COLS: &str =
    "drive_id, account_id, drive_name, is_team_drive, start_page_token,
                    watch_channel_id, watch_resource_id, watch_expiration, total_nodes,
                    last_full_sync_at, last_inc_sync_at, remark, pool_id,
                    pull_concurrency_mode, pull_concurrency, pull_calibrated_at, watch_account_id,
                    pull_stream_cap, provider_type, provider_config_json";

impl BlockingReadDb {
    pub(super) fn drive_record_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<DriveRecord> {
        let full_s: Option<String> = r.get(9)?;
        let inc_s: Option<String> = r.get(10)?;
        let mode_s: String = r
            .get::<_, Option<String>>(13)?
            .unwrap_or_else(|| "auto".to_string());
        let conc_i: i64 = r.get::<_, Option<i64>>(14)?.unwrap_or(0);
        let cal_s: Option<String> = r.get(15)?;
        let cap_i: i64 = r.get::<_, Option<i64>>(17)?.unwrap_or(0);
        let provider_type_s: String = r
            .get::<_, Option<String>>(18)?
            .unwrap_or_else(|| "google_drive".to_string());
        let provider_config_json: String = r
            .get::<_, Option<String>>(19)?
            .unwrap_or_else(|| "{}".to_string());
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
            provider_type: CloudProviderType::from_db_str(&provider_type_s),
            provider_config_json,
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
            "SELECT {} FROM gd_drives ORDER BY drive_name ASC, drive_id ASC",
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

    pub fn list_expiring_watch_drives(
        &self,
        max_expiration_ms: i64,
    ) -> Result<Vec<super::DriveWatchSnapshot>> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare(
            "SELECT drive_id, drive_name, watch_channel_id, watch_expiration
             FROM gd_drives
             WHERE watch_channel_id != ''
               AND watch_expiration IS NOT NULL
               AND watch_expiration <= ?1
             ORDER BY drive_id ASC",
        )?;
        let rows = stmt.query_map(params![max_expiration_ms], |r| {
            Ok(super::DriveWatchSnapshot {
                drive_id: r.get(0)?,
                drive_name: r.get(1)?,
                watch_channel_id: r.get(2)?,
                watch_expiration: r.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}
