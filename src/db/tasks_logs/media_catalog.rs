use crate::db::{deserialize_json_row, BlockingReadDb, BlockingWriteDb};
use crate::models::{MediaMetaCacheRecord, MediaMigrationRule, MediaSeriesOverrideRecord};
use anyhow::Result;
use rusqlite::{params, OptionalExtension, Row};
use std::collections::HashMap;

fn map_meta_cache_row(row: &Row<'_>) -> rusqlite::Result<MediaMetaCacheRecord> {
    Ok(MediaMetaCacheRecord {
        cache_key: row.get(0)?,
        provider: row.get(1)?,
        payload_json: row.get(2)?,
        fetched_at: row.get(3)?,
        expires_at: row.get(4)?,
    })
}

fn map_series_override_row(row: &Row<'_>) -> rusqlite::Result<MediaSeriesOverrideRecord> {
    Ok(MediaSeriesOverrideRecord {
        series_key: row.get(0)?,
        tmdb_id: row.get(1)?,
        bangumi_id: row.get(2)?,
        grouping_mode: row.get(3)?,
        episode_group_id: row.get(4)?,
        episode_group_name: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

impl BlockingReadDb {
    pub fn get_media_meta_cache(
        &self,
        cache_key: &str,
        now_ts: i64,
    ) -> Result<Option<MediaMetaCacheRecord>> {
        if cache_key.trim().is_empty() {
            return Ok(None);
        }
        let conn = self.read_conn()?;
        let rec = conn
            .query_row(
                "SELECT cache_key, provider, payload_json, fetched_at, expires_at
                 FROM media_meta_cache
                 WHERE cache_key = ?1 AND expires_at > ?2",
                params![cache_key, now_ts],
                map_meta_cache_row,
            )
            .optional()?;
        Ok(rec)
    }

    pub fn list_fresh_media_meta_cache(
        &self,
        now_ts: i64,
    ) -> Result<HashMap<String, MediaMetaCacheRecord>> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare(
            "SELECT cache_key, provider, payload_json, fetched_at, expires_at
             FROM media_meta_cache
             WHERE expires_at > ?1",
        )?;
        let rows = stmt.query_map(params![now_ts], map_meta_cache_row)?;
        let mut out = HashMap::new();
        for row in rows {
            let rec = row?;
            out.insert(rec.cache_key.clone(), rec);
        }
        Ok(out)
    }

    pub fn get_media_series_override(
        &self,
        series_key: &str,
    ) -> Result<Option<MediaSeriesOverrideRecord>> {
        if series_key.trim().is_empty() {
            return Ok(None);
        }
        let conn = self.read_conn()?;
        let rec = conn
            .query_row(
                "SELECT series_key, tmdb_id, bangumi_id, grouping_mode, episode_group_id,
                        episode_group_name, updated_at
                 FROM media_series_overrides
                 WHERE series_key = ?1",
                params![series_key],
                map_series_override_row,
            )
            .optional()?;
        Ok(rec)
    }

    pub fn list_media_series_overrides(
        &self,
    ) -> Result<HashMap<String, MediaSeriesOverrideRecord>> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare(
            "SELECT series_key, tmdb_id, bangumi_id, grouping_mode, episode_group_id,
                    episode_group_name, updated_at
             FROM media_series_overrides",
        )?;
        let rows = stmt.query_map([], map_series_override_row)?;
        let mut out = HashMap::new();
        for row in rows {
            let rec = row?;
            out.insert(rec.series_key.clone(), rec);
        }
        Ok(out)
    }

    pub fn list_media_migration_rules(&self) -> Result<Vec<MediaMigrationRule>> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, json FROM media_migration_rules ORDER BY name COLLATE NOCASE ASC, id ASC",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (id, raw) = row?;
            if let Some(rule) =
                deserialize_json_row::<MediaMigrationRule>("media_migration_rules", &id, &raw)
            {
                out.push(rule);
            }
        }
        Ok(out)
    }

    pub fn get_media_migration_rule(&self, id: &str) -> Result<Option<MediaMigrationRule>> {
        let conn = self.read_conn()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT json FROM media_migration_rules WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|s| {
            deserialize_json_row::<MediaMigrationRule>("media_migration_rules", id, &s)
        }))
    }
}

impl BlockingWriteDb {
    pub fn upsert_media_meta_cache(&self, rec: &MediaMetaCacheRecord) -> Result<()> {
        self.with_immediate_tx(|tx| {
            tx.execute(
                "INSERT INTO media_meta_cache (cache_key, provider, payload_json, fetched_at, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(cache_key) DO UPDATE SET
                   provider = excluded.provider,
                   payload_json = excluded.payload_json,
                   fetched_at = excluded.fetched_at,
                   expires_at = excluded.expires_at",
                params![
                    rec.cache_key,
                    rec.provider,
                    rec.payload_json,
                    rec.fetched_at,
                    rec.expires_at
                ],
            )?;
            Ok(())
        })
    }

    pub fn prune_expired_media_meta_cache(&self, now_ts: i64) -> Result<usize> {
        self.with_immediate_tx(|tx| {
            let removed = tx.execute(
                "DELETE FROM media_meta_cache WHERE expires_at <= ?1",
                params![now_ts],
            )?;
            Ok(removed)
        })
    }

    pub fn upsert_media_series_override(&self, rec: &MediaSeriesOverrideRecord) -> Result<()> {
        self.with_immediate_tx(|tx| {
            tx.execute(
                "INSERT INTO media_series_overrides (
                    series_key, tmdb_id, bangumi_id, grouping_mode,
                    episode_group_id, episode_group_name, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(series_key) DO UPDATE SET
                    tmdb_id = excluded.tmdb_id,
                    bangumi_id = excluded.bangumi_id,
                    grouping_mode = excluded.grouping_mode,
                    episode_group_id = excluded.episode_group_id,
                    episode_group_name = excluded.episode_group_name,
                    updated_at = excluded.updated_at",
                params![
                    rec.series_key,
                    rec.tmdb_id,
                    rec.bangumi_id,
                    rec.grouping_mode,
                    rec.episode_group_id,
                    rec.episode_group_name,
                    rec.updated_at
                ],
            )?;
            Ok(())
        })
    }

    pub fn upsert_media_migration_rule(&self, rule: &MediaMigrationRule) -> Result<()> {
        let json = serde_json::to_string(rule)?;
        self.with_immediate_tx(|tx| {
            tx.execute(
                "INSERT INTO media_migration_rules (id, name, enabled, json)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    enabled = excluded.enabled,
                    json = excluded.json",
                params![rule.id, rule.name, i64::from(rule.enabled), json],
            )?;
            Ok(())
        })
    }

    pub fn delete_media_migration_rule(&self, id: &str) -> Result<bool> {
        self.with_immediate_tx(|tx| {
            let removed = tx.execute(
                "DELETE FROM media_migration_rules WHERE id = ?1",
                params![id],
            )?;
            Ok(removed > 0)
        })
    }
}
