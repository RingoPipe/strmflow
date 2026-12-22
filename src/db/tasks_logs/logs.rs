use crate::db::{BlockingReadDb, BlockingWriteDb};
use crate::models::{MediaActivityRecord, SyncExecutionStats};
use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::params;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct OverviewCounts {
    pub total_accounts: usize,
    pub total_drives: usize,
    pub total_indexed_nodes: i64,
    pub total_tasks: usize,
    pub enabled_tasks: usize,
    pub active_watches: usize,
    pub pending_approvals: usize,
    pub today_completed_tasks: usize,
    pub history_completed_tasks: usize,
}

pub(super) fn utc_day_bounds(now: DateTime<Utc>) -> (String, String) {
    let date = now.date_naive();
    let start_naive = date.and_hms_opt(0, 0, 0).expect("valid UTC midnight");
    let end_naive = (date + chrono::Days::new(1))
        .and_hms_opt(0, 0, 0)
        .expect("valid next UTC midnight");
    let start = DateTime::<Utc>::from_naive_utc_and_offset(start_naive, Utc);
    let end = DateTime::<Utc>::from_naive_utc_and_offset(end_naive, Utc);
    (start.to_rfc3339(), end.to_rfc3339())
}

fn count_completed_runs_on_conn(
    conn: &rusqlite::Connection,
    now: DateTime<Utc>,
) -> Result<(usize, usize)> {
    let total: i64 = conn.query_row("SELECT COUNT(*) FROM sync_history", [], |r| r.get(0))?;
    let (day_start, next_day_start) = utc_day_bounds(now);
    let today: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sync_history WHERE created_at >= ?1 AND created_at < ?2",
        params![day_start, next_day_start],
        |r| r.get(0),
    )?;
    Ok((today as usize, total as usize))
}

impl BlockingReadDb {
    pub fn count_completed_runs(&self) -> Result<(usize, usize)> {
        self.count_completed_runs_at(Utc::now())
    }

    pub(crate) fn count_completed_runs_at(&self, now: DateTime<Utc>) -> Result<(usize, usize)> {
        let conn = self.read_conn()?;
        count_completed_runs_on_conn(&conn, now)
    }

    pub fn get_overview_counts(&self) -> Result<OverviewCounts> {
        let conn = self.read_conn()?;
        let total_accounts: i64 =
            conn.query_row("SELECT COUNT(*) FROM gd_accounts", [], |r| r.get(0))?;
        let (total_drives, total_indexed_nodes, active_watches): (i64, i64, i64) = conn.query_row(
            "SELECT
                COUNT(*),
                COALESCE(SUM(total_nodes), 0),
                COALESCE(SUM(CASE WHEN watch_channel_id != '' THEN 1 ELSE 0 END), 0)
             FROM gd_drives",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let (total_tasks, enabled_tasks): (i64, i64) = conn.query_row(
            "SELECT
                COUNT(*),
                COALESCE(
                    SUM(
                        CASE
                            WHEN json_valid(json) AND COALESCE(json_extract(json, '$.enabled'), 1) != 0
                            THEN 1
                            ELSE 0
                        END
                    ),
                    0
                )
             FROM sync_tasks",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let pending_approvals: i64 =
            conn.query_row("SELECT COUNT(*) FROM pending_approvals", [], |r| r.get(0))?;
        let (today_completed_tasks, history_completed_tasks) =
            match count_completed_runs_on_conn(&conn, Utc::now()) {
                Ok(counts) => counts,
                Err(err) => {
                    tracing::warn!(
                        error = %err,
                        "get_overview_counts failed to count completed runs; falling back to (0, 0)"
                    );
                    (0, 0)
                }
            };

        Ok(OverviewCounts {
            total_accounts: total_accounts.max(0) as usize,
            total_drives: total_drives.max(0) as usize,
            total_indexed_nodes,
            total_tasks: total_tasks.max(0) as usize,
            enabled_tasks: enabled_tasks.max(0) as usize,
            active_watches: active_watches.max(0) as usize,
            pending_approvals: pending_approvals.max(0) as usize,
            today_completed_tasks,
            history_completed_tasks,
        })
    }

    pub fn list_history(&self, limit: usize) -> Result<Vec<(String, SyncExecutionStats)>> {
        let conn = self.read_conn()?;
        let mut stmt = conn
            .prepare("SELECT id, created_at, json FROM sync_history ORDER BY id DESC LIMIT ?1")?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (id, ts, js) = r?;
            let id_str = id.to_string();
            if let Some(st) =
                crate::db::deserialize_json_row::<SyncExecutionStats>("sync_history", &id_str, &js)
            {
                out.push((ts, st));
            }
        }
        Ok(out)
    }

    pub fn list_media_activities(
        &self,
        actions: &[&str],
        limit: usize,
    ) -> Result<Vec<MediaActivityRecord>> {
        if actions.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = actions.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT id, created_at, task_id, task_name, action,
                    media_title, episode_label, file_name, rel_path,
                    file_size, meta_gc_count
             FROM media_activity
             WHERE action IN ({})
             ORDER BY id DESC LIMIT ?",
            placeholders
        );
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare(&sql)?;
        let mut param_vals: Vec<rusqlite::types::Value> = actions
            .iter()
            .map(|a| rusqlite::types::Value::Text((*a).to_string()))
            .collect();
        param_vals.push(rusqlite::types::Value::Integer(limit as i64));
        let rows = stmt.query_map(rusqlite::params_from_iter(param_vals), |r| {
            Ok(MediaActivityRecord {
                id: r.get(0)?,
                created_at: r.get(1)?,
                task_id: r.get(2)?,
                task_name: r.get(3)?,
                action: r.get(4)?,
                media_title: r.get(5)?,
                episode_label: r.get(6)?,
                file_name: r.get(7)?,
                rel_path: r.get(8)?,
                file_size: r.get(9)?,
                meta_gc_count: r.get::<_, i64>(10)?.max(0) as usize,
                poster_url: None,
                emby_web_url: None,
                release_summary: None,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn count_today_media_activities(&self) -> Result<(usize, usize)> {
        self.count_today_media_activities_at(Utc::now())
    }

    pub(crate) fn count_today_media_activities_at(
        &self,
        now: DateTime<Utc>,
    ) -> Result<(usize, usize)> {
        let conn = self.read_conn()?;
        let (day_start, next_day_start) = utc_day_bounds(now);
        let (added, deleted): (i64, i64) = conn.query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN action IN ('added', 'updated') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN action IN ('deleted', 'folder_deleted') THEN 1 ELSE 0 END), 0)
             FROM media_activity
             WHERE created_at >= ?1 AND created_at < ?2",
            params![day_start, next_day_start],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok((added as usize, deleted as usize))
    }
}

impl BlockingWriteDb {
    pub fn append_history(&self, stats: &SyncExecutionStats) -> Result<()> {
        let s = serde_json::to_string(stats)?;
        let created_at = Utc::now().to_rfc3339();
        self.with_immediate_tx(|tx| {
            tx.execute(
                "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)",
                params![created_at, stats.task_id, s],
            )?;
            tx.execute(
                "DELETE FROM sync_history WHERE id NOT IN (
                    SELECT id FROM sync_history ORDER BY id DESC LIMIT 500
                )",
                [],
            )?;
            Ok(())
        })
    }

    pub fn append_media_activities(&self, records: &[MediaActivityRecord]) -> Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_writer();
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO media_activity (
                    created_at, task_id, task_name, action,
                    media_title, episode_label, file_name, rel_path,
                    file_size, meta_gc_count
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for rec in records {
                stmt.execute(params![
                    rec.created_at,
                    rec.task_id,
                    rec.task_name,
                    rec.action,
                    rec.media_title,
                    rec.episode_label,
                    rec.file_name,
                    rec.rel_path,
                    rec.file_size,
                    rec.meta_gc_count as i64,
                ])?;
            }
        }
        tx.execute(
            "DELETE FROM media_activity WHERE id NOT IN (
                SELECT id FROM media_activity ORDER BY id DESC LIMIT 600
            )",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }
}
