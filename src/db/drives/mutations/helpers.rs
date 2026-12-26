use crate::db::nodes::UPSERT_GD_NODE_SQL;
use crate::models::DriveRecord;
use rusqlite::params;

pub(super) fn upsert_drive_root_node(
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

pub(in super::super) fn upsert_drive_row_on_tx(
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
            pull_stream_cap, provider_type, provider_config_json
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)",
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
            i64::try_from(d.pull_concurrency).unwrap_or(i64::MAX),
            d.pull_calibrated_at.map(|t| t.to_rfc3339()),
            d.watch_account_id,
            i64::try_from(d.pull_stream_cap).unwrap_or(i64::MAX),
            d.provider_type.as_str(),
            d.provider_config_json,
        ],
    )?;
    Ok(())
}
