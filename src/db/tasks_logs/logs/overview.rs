use super::helpers::{count_completed_runs_on_conn, utc_day_bounds};
use crate::db::BlockingReadDb;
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

impl BlockingReadDb {
    pub fn count_completed_runs(&self) -> Result<(usize, usize)> {
        self.count_completed_runs_at(Utc::now())
    }

    pub(crate) fn count_completed_runs_at(&self, now: DateTime<Utc>) -> Result<(usize, usize)> {
        let conn = self.read_conn()?;
        count_completed_runs_on_conn(&conn, now)
    }

    pub fn get_overview_counts(&self) -> Result<OverviewCounts> {
        let mut conn = self.read_conn()?;
        let tx = conn.transaction()?;
        let total_accounts: i64 =
            tx.query_row("SELECT COUNT(*) FROM gd_accounts", [], |r| r.get(0))?;
        let (total_drives, total_indexed_nodes, active_watches): (i64, i64, i64) = tx.query_row(
            "SELECT
                COUNT(*),
                COALESCE(SUM(total_nodes), 0),
                COALESCE(SUM(CASE WHEN watch_channel_id != '' THEN 1 ELSE 0 END), 0)
             FROM gd_drives",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let (total_tasks, enabled_tasks): (i64, i64) = tx.query_row(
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
            tx.query_row("SELECT COUNT(*) FROM pending_approvals", [], |r| r.get(0))?;
        let (today_completed_tasks, history_completed_tasks) =
            match count_completed_runs_on_conn(&tx, Utc::now()) {
                Ok(counts) => counts,
                Err(err) => {
                    tracing::warn!(
                        error = %err,
                        "get_overview_counts failed to count completed runs; falling back to (0, 0)"
                    );
                    (0, 0)
                }
            };
        tx.finish()?;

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
        Ok((added.max(0) as usize, deleted.max(0) as usize))
    }
}
