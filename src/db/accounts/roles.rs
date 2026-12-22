use crate::db::{BlockingReadDb, BlockingWriteDb};
use crate::models::AccountDriveRole;
use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, Row, TransactionBehavior};
use std::collections::HashMap;

fn map_account_drive_role_row(r: &Row<'_>) -> rusqlite::Result<AccountDriveRole> {
    let checked_s: String = r.get(7)?;
    Ok(AccountDriveRole {
        account_id: r.get(0)?,
        drive_id: r.get(1)?,
        role: r.get(2)?,
        can_read: r.get::<_, i64>(3)? != 0,
        can_upload: r.get::<_, i64>(4)? != 0,
        can_trash_move: r.get::<_, i64>(5)? != 0,
        error: r.get(6)?,
        checked_at: DateTime::parse_from_rfc3339(&checked_s)
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now()),
    })
}

impl BlockingWriteDb {
    pub fn upsert_account_drive_role(&self, r: &AccountDriveRole) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO gd_account_drive_roles (
                account_id, drive_id, role, can_read, can_upload, can_trash_move, error, checked_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                r.account_id,
                r.drive_id,
                r.role,
                if r.can_read { 1 } else { 0 },
                if r.can_upload { 1 } else { 0 },
                if r.can_trash_move { 1 } else { 0 },
                r.error,
                r.checked_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn upsert_account_drive_roles_batch(&self, roles: &[AccountDriveRole]) -> Result<()> {
        if roles.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO gd_account_drive_roles (
                    account_id, drive_id, role, can_read, can_upload, can_trash_move, error, checked_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for r in roles {
                stmt.execute(params![
                    r.account_id,
                    r.drive_id,
                    r.role,
                    if r.can_read { 1 } else { 0 },
                    if r.can_upload { 1 } else { 0 },
                    if r.can_trash_move { 1 } else { 0 },
                    r.error,
                    r.checked_at.to_rfc3339(),
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

impl BlockingReadDb {
    pub fn list_account_drive_roles(&self) -> Result<Vec<AccountDriveRole>> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare(
            "SELECT account_id, drive_id, role, can_read, can_upload, can_trash_move, error, checked_at
             FROM gd_account_drive_roles ORDER BY drive_id ASC, account_id ASC",
        )?;
        let rows = stmt.query_map([], map_account_drive_role_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_account_drive_roles_for_drive(
        &self,
        drive_id: &str,
    ) -> Result<HashMap<String, AccountDriveRole>> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare(
            "SELECT account_id, drive_id, role, can_read, can_upload, can_trash_move, error, checked_at
             FROM gd_account_drive_roles WHERE drive_id = ?1",
        )?;
        let rows = stmt.query_map(params![drive_id], map_account_drive_role_row)?;
        let mut out = HashMap::new();
        for row in rows {
            let item = row?;
            out.insert(item.account_id.clone(), item);
        }
        Ok(out)
    }
}
