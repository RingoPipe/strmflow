use crate::db::BlockingWriteDb;
use anyhow::Result;
use chrono::Utc;
use rusqlite::params;

impl BlockingWriteDb {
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
            params![
                drive_id,
                i64::try_from(concurrency.max(1)).unwrap_or(i64::MAX),
                cal_ts
            ],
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
