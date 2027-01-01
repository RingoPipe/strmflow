use super::super::ServiceAccountImportItem;
use super::mutations::save_pool_in_tx;
use super::queries::load_pool_in_tx;
use crate::db::BlockingWriteDb;
use crate::models::{AccountPool, GoogleAccount, GoogleAuthType, PoolScheduleStrategy};
use anyhow::Result;
use chrono::Utc;
use rusqlite::{params, Transaction, TransactionBehavior};

use std::collections::{HashMap, HashSet};

fn load_existing_service_accounts_by_email(
    tx: &Transaction<'_>,
) -> Result<HashMap<String, GoogleAccount>> {
    let mut stmt = tx.prepare("SELECT id, json FROM gd_accounts ORDER BY rowid ASC")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = HashMap::new();
    for r in rows {
        let (id, raw) = r?;
        if let Some(a) = crate::db::deserialize_json_row::<GoogleAccount>("gd_accounts", &id, &raw)
        {
            if a.is_service_account() {
                out.entry(a.email.to_ascii_lowercase()).or_insert(a);
            }
        }
    }
    Ok(out)
}

fn build_service_account(
    existing: Option<&GoogleAccount>,
    item: &ServiceAccountImportItem,
) -> GoogleAccount {
    GoogleAccount {
        id: existing
            .map(|e| e.id.clone())
            .unwrap_or_else(|| format!("sa-{}", uuid::Uuid::new_v4().simple())),
        name: existing
            .map(|e| e.name.clone())
            .unwrap_or_else(|| item.default_label.clone()),
        email: item.email.clone(),
        auth_type: GoogleAuthType::ServiceAccount,
        client_id: item.client_id.clone(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: item.sa_private_key.clone(),
        sa_project_id: item.sa_project_id.clone(),
        sa_token_uri: item.sa_token_uri.clone(),
        oauth_scopes: String::new(),
        qps_limit: item.qps_limit,
        enabled: true,
        read_only_lock: item.read_only_lock,
        created_at: existing.map(|e| e.created_at).unwrap_or_else(Utc::now),
    }
}

fn attach_imported_accounts_to_pool(
    tx: &Transaction<'_>,
    pool_id: &str,
    new_pool_name: &str,
    added_ids: &[String],
) -> Result<Option<String>> {
    if !pool_id.is_empty() {
        if let Some(mut pool) = load_pool_in_tx(tx, pool_id)? {
            let mut existing_ids: HashSet<String> = pool.account_ids.iter().cloned().collect();
            for aid in added_ids {
                if existing_ids.insert(aid.clone()) {
                    pool.account_ids.push(aid.clone());
                }
            }
            save_pool_in_tx(tx, &pool)?;
            return Ok(Some(pool.id));
        }
        return Ok(None);
    }

    if !new_pool_name.is_empty() && !added_ids.is_empty() {
        let pool = AccountPool {
            id: format!("pool-{}", uuid::Uuid::new_v4().simple()),
            name: new_pool_name.to_string(),
            description: format!("由 {} 个 Service Account 自动创建", added_ids.len()),
            account_ids: added_ids.to_vec(),
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 0,
            cooldown_base_secs: 15,
            created_at: Utc::now(),
        };
        save_pool_in_tx(tx, &pool)?;
        return Ok(Some(pool.id));
    }

    Ok(None)
}

impl BlockingWriteDb {
    pub fn import_service_accounts_tx(
        &self,
        items: &[ServiceAccountImportItem],
        pool_id: &str,
        new_pool_name: &str,
    ) -> Result<(usize, usize, Vec<String>, Option<String>)> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let mut existing_accounts = load_existing_service_accounts_by_email(&tx)?;
        let mut added_ids = Vec::with_capacity(items.len());
        let mut seen_added_ids = HashSet::with_capacity(items.len());
        let mut updated_count = 0usize;
        let mut created_count = 0usize;

        {
            let mut upsert_stmt =
                tx.prepare("INSERT OR REPLACE INTO gd_accounts (id, json) VALUES (?1, ?2)")?;
            for item in items {
                let email_key = item.email.to_ascii_lowercase();
                let existing = existing_accounts.get(&email_key);
                let existed = existing.is_some();

                let acc = build_service_account(existing, item);
                let s = serde_json::to_string(&acc)?;
                upsert_stmt.execute(params![acc.id, s])?;

                if seen_added_ids.insert(acc.id.clone()) {
                    added_ids.push(acc.id.clone());
                }
                existing_accounts.insert(email_key, acc);
                if existed {
                    updated_count += 1;
                } else {
                    created_count += 1;
                }
            }
        }

        let attached_pool_id =
            attach_imported_accounts_to_pool(&tx, pool_id, new_pool_name, &added_ids)?;

        tx.commit()?;
        Ok((created_count, updated_count, added_ids, attached_pool_id))
    }
}
