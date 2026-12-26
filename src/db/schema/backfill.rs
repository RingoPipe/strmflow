use crate::db::{deserialize_json_row, Database};
use crate::models::{parse_media_title_and_episode, SyncExecutionStats};
use anyhow::Result;
use rusqlite::{params, Transaction};
use std::collections::VecDeque;

impl Database {
    /// Versioned one-time backfill from `sync_history` when `media_activity` is empty, capped at 600 rows.
    pub(super) fn backfill_media_activity(tx: &Transaction<'_>) -> Result<()> {
        let existing_count: i64 =
            tx.query_row("SELECT COUNT(*) FROM media_activity", [], |r| r.get(0))?;
        if existing_count > 0 {
            return Ok(());
        }

        let rows: Vec<(i64, String, String)> = {
            let mut stmt =
                tx.prepare("SELECT id, created_at, json FROM sync_history ORDER BY id ASC")?;
            let mapped = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            mapped.collect::<std::result::Result<Vec<_>, _>>()?
        };

        struct BackfillRow {
            created_at: String,
            task_id: String,
            task_name: String,
            action: &'static str,
            media_title: String,
            episode_label: String,
            file_name: String,
            rel_path: String,
            meta_gc_count: i64,
        }

        const MAX_BACKFILL_ROWS: usize = 600;
        let mut pending: VecDeque<BackfillRow> = VecDeque::with_capacity(MAX_BACKFILL_ROWS);
        for (id, ts, js) in rows {
            let id_str = id.to_string();
            if let Some(st) =
                deserialize_json_row::<SyncExecutionStats>("sync_history", &id_str, &js)
            {
                if st.dry_run {
                    continue;
                }
                for act in &st.sample_actions {
                    let (kind, raw_path) = if let Some(rest) = act.strip_prefix("[+STRM] ") {
                        ("added", rest)
                    } else if let Some(rest) = act.strip_prefix("[-STRM] ") {
                        ("deleted", rest)
                    } else if let Some(rest) = act.strip_prefix("[-目录] ") {
                        ("folder_deleted", rest.split(" (-").next().unwrap_or(rest))
                    } else if let Some(rest) = act.strip_prefix("[整目录删除] ") {
                        ("folder_deleted", rest)
                    } else if let Some(rest) = act.strip_prefix("[同名保护] ") {
                        ("spared", rest)
                    } else {
                        continue;
                    };
                    let (title, ep, fname) = parse_media_title_and_episode(raw_path);
                    let meta_gc = if kind == "deleted" {
                        i64::try_from(st.meta_deleted_or_gc).unwrap_or(i64::MAX)
                    } else {
                        0
                    };
                    if pending.len() == MAX_BACKFILL_ROWS {
                        pending.pop_front();
                    }
                    pending.push_back(BackfillRow {
                        created_at: ts.clone(),
                        task_id: st.task_id.clone(),
                        task_name: st.task_name.clone(),
                        action: kind,
                        media_title: title,
                        episode_label: ep,
                        file_name: fname,
                        rel_path: raw_path.to_string(),
                        meta_gc_count: meta_gc,
                    });
                }
            }
        }

        let mut insert_stmt = tx.prepare(
            "INSERT INTO media_activity (created_at, task_id, task_name, action, media_title, episode_label, file_name, rel_path, file_size, meta_gc_count)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9)",
        )?;
        for row in pending {
            insert_stmt.execute(params![
                row.created_at,
                row.task_id,
                row.task_name,
                row.action,
                row.media_title,
                row.episode_label,
                row.file_name,
                row.rel_path,
                row.meta_gc_count
            ])?;
        }
        Ok(())
    }
}
