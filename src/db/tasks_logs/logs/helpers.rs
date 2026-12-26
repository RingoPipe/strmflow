use crate::models::MediaActivityRecord;
use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::params;

pub(in crate::db::tasks_logs) fn utc_day_bounds(now: DateTime<Utc>) -> (String, String) {
    let date = now.date_naive();
    let start_naive = date.and_hms_opt(0, 0, 0).expect("valid UTC midnight");
    let end_naive = date
        .succ_opt()
        .and_then(|next| next.and_hms_opt(0, 0, 0))
        .unwrap_or(chrono::NaiveDateTime::MAX);
    let start = DateTime::<Utc>::from_naive_utc_and_offset(start_naive, Utc);
    let end = DateTime::<Utc>::from_naive_utc_and_offset(end_naive, Utc);
    (start.to_rfc3339(), end.to_rfc3339())
}

pub(super) fn count_completed_runs_on_conn(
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
    Ok((today.max(0) as usize, total.max(0) as usize))
}

pub(super) fn map_media_activity_row(
    r: &rusqlite::Row<'_>,
) -> rusqlite::Result<MediaActivityRecord> {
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
}
