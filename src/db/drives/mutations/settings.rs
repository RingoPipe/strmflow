use super::super::queries::DRIVE_SELECT_COLS;
use super::super::{ClearedWatchChannel, DriveSettingsUpdate, DriveSettingsUpdateOutcome};
use super::helpers::upsert_drive_root_node;
use crate::db::{BlockingReadDb, BlockingWriteDb};
use crate::models::DriveRecord;
use anyhow::Result;
use rusqlite::{params, OptionalExtension, TransactionBehavior};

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
        let new_provider_type = update.provider_type.unwrap_or(current.provider_type);
        let new_provider_config_json = update
            .provider_config_json
            .clone()
            .unwrap_or_else(|| current.provider_config_json.clone());

        let new_eff_watch_id = if !new_watch_account_id.is_empty() {
            new_watch_account_id.as_str()
        } else {
            new_account_id.as_str()
        };
        let clear_watch = new_eff_watch_id != old_eff_watch_id
            && (!current.watch_channel_id.is_empty() || !current.watch_resource_id.is_empty());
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
                 watch_expiration = CASE WHEN ?11 != 0 THEN NULL ELSE watch_expiration END,
                 provider_type = ?12,
                 provider_config_json = ?13
             WHERE drive_id = ?1",
            params![
                drive_id,
                new_account_id,
                new_watch_account_id,
                new_pool_id,
                new_pull_concurrency_mode,
                i64::try_from(new_pull_concurrency).unwrap_or(i64::MAX),
                i64::try_from(new_pull_stream_cap).unwrap_or(i64::MAX),
                if clear_calibration { 1i64 } else { 0i64 },
                new_drive_name,
                new_remark,
                if clear_watch { 1i64 } else { 0i64 },
                new_provider_type.as_str(),
                new_provider_config_json,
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
}
