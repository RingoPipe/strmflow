use super::super::snapshot_validation::{
    ensure_external_sqlite_snapshot_checkpointed, resolve_confined_sqlite_import_path,
    validate_imported_drive_name,
};
use crate::models::{CloudNode, DriveRecord};
use chrono::Utc;
use std::collections::HashSet;
use std::path::Path;

pub(super) type ImportedDriveBatch = (Vec<(DriveRecord, Vec<CloudNode>)>, usize);

const MAX_IMPORT_DRIVES: usize = 500;
const MAX_IMPORT_NODES: usize = 500_000;

fn ensure_base_table_exists(conn: &rusqlite::Connection, table_name: &str) -> anyhow::Result<()> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        [table_name],
        |r| r.get(0),
    )?;
    if !exists {
        anyhow::bail!(
            "外部 SQLite 快照缺少有效的数据表 '{}'（仅支持普通数据表，不支持视图或虚拟表）",
            table_name
        );
    }
    Ok(())
}

fn validate_imported_id(label: &str, raw: &str) -> anyhow::Result<()> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || raw.chars().any(|c| c.is_control()) {
        anyhow::bail!("外部快照包含非法的 {}（不能为空或包含控制字符）", label);
    }
    Ok(())
}

pub(super) fn scan_external_sqlite_snapshot(
    raw_sqlite_path: &str,
    import_root: &Path,
    account_id: &str,
    #[cfg(test)] on_sqlite_scan: Option<Box<dyn FnOnce() + Send>>,
) -> anyhow::Result<ImportedDriveBatch> {
    let canonical_path = resolve_confined_sqlite_import_path(raw_sqlite_path, import_root)?;
    ensure_external_sqlite_snapshot_checkpointed(&canonical_path)?;

    // Open strictly read-only without SQLITE_OPEN_CREATE or SQLITE_OPEN_URI.
    // Imported snapshots must already be checkpointed or in rollback journal mode so
    // SQLite does not miss uncheckpointed WAL frames or create sidecar files.
    let src_conn = rusqlite::Connection::open_with_flags(
        &canonical_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    src_conn.execute_batch("PRAGMA trusted_schema = OFF; PRAGMA query_only = ON;")?;
    ensure_base_table_exists(&src_conn, "gd_drives")?;
    ensure_base_table_exists(&src_conn, "gd_nodes")?;
    #[cfg(test)]
    if let Some(hook) = on_sqlite_scan {
        hook();
    }

    let mut d_stmt =
        src_conn.prepare("SELECT drive_id, drive_name, start_page_token FROM gd_drives")?;
    let mut drives: Vec<(String, String, String)> = Vec::new();
    let mut d_rows = d_stmt.query([])?;
    while let Some(r) = d_rows.next()? {
        if drives.len() >= MAX_IMPORT_DRIVES {
            anyhow::bail!(
                "外部快照包含过多共享盘（超过上限 {} 个）",
                MAX_IMPORT_DRIVES
            );
        }
        drives.push((r.get(0)?, r.get(1)?, r.get(2)?));
    }

    let mut seen_drive_ids: HashSet<&str> = HashSet::with_capacity(drives.len());
    let mut prepared: Vec<(DriveRecord, Vec<CloudNode>)> = Vec::with_capacity(drives.len());
    let mut total_imported = 0usize;
    let mut n_stmt = src_conn.prepare(
        "SELECT id, parent_id, name, is_dir, size FROM gd_nodes WHERE drive_id = ?1 AND id != ?1",
    )?;
    for (did, dname, tok) in &drives {
        validate_imported_id("drive_id", did)?;
        if !seen_drive_ids.insert(did.as_str()) {
            anyhow::bail!("外部快照包含重复的共享盘 drive_id: {}", did);
        }
        validate_imported_drive_name(dname)
            .map_err(|e| anyhow::anyhow!("导入的共享盘名称不合法 ({}): {}", did, e))?;

        let mut nodes: Vec<CloudNode> = Vec::new();
        let mut n_rows = n_stmt.query([did])?;
        while let Some(r) = n_rows.next()? {
            if total_imported.saturating_add(nodes.len()) >= MAX_IMPORT_NODES {
                anyhow::bail!(
                    "外部快照包含过多目录树节点（超过上限 {} 条）",
                    MAX_IMPORT_NODES
                );
            }
            let node_id: String = r.get(0)?;
            validate_imported_id("node.id", &node_id)?;
            let node_name: String = r.get(2)?;
            validate_imported_drive_name(&node_name)
                .map_err(|e| anyhow::anyhow!("导入的节点名称不合法 (id={}): {}", node_id, e))?;
            let is_dir = r.get::<_, i64>(3)? != 0;
            nodes.push(CloudNode {
                id: node_id,
                drive_id: did.clone(),
                parent_id: r.get(1)?,
                name: node_name,
                mime_type: if is_dir {
                    "application/vnd.google-apps.folder".into()
                } else {
                    "application/octet-stream".into()
                },
                is_dir,
                size: r.get(4)?,
                md5_checksum: String::new(),
                modified_time: 0,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            });
        }

        let rec = DriveRecord {
            drive_id: did.clone(),
            account_id: account_id.to_string(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: dname.clone(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: tok.clone(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: nodes.len() as i64,
            last_full_sync_at: Some(Utc::now()),
            last_inc_sync_at: None,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        };
        total_imported += nodes.len();
        prepared.push((rec, nodes));
    }

    Ok((prepared, total_imported))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_snapshot_db(
        path: &Path,
        drives: &[(&str, &str, &str)],
        nodes: &[(&str, &str, &str, &str, i64, i64)],
    ) {
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE gd_drives (drive_id TEXT, drive_name TEXT, start_page_token TEXT);
             CREATE TABLE gd_nodes (id TEXT, drive_id TEXT, parent_id TEXT, name TEXT, is_dir INTEGER, size INTEGER);",
        )
        .unwrap();
        for (did, name, tok) in drives {
            conn.execute(
                "INSERT INTO gd_drives (drive_id, drive_name, start_page_token) VALUES (?1, ?2, ?3)",
                rusqlite::params![did, name, tok],
            )
            .unwrap();
        }
        for (id, did, parent, name, is_dir, size) in nodes {
            conn.execute(
                "INSERT INTO gd_nodes (id, drive_id, parent_id, name, is_dir, size) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![id, did, parent, name, is_dir, size],
            )
            .unwrap();
        }
    }

    #[test]
    fn scan_external_sqlite_snapshot_reads_drives_excludes_self_root_and_rejects_invalid_data() {
        let dir = tempfile::TempDir::new().unwrap();

        let ok_db = dir.path().join("valid.db");
        create_snapshot_db(
            &ok_db,
            &[("td-1", "Movies", "tok-1")],
            &[
                ("td-1", "td-1", "", "Movies", 1, 0),
                ("dir-1", "td-1", "td-1", "Action", 1, 0),
                ("file-1", "td-1", "dir-1", "Dune.mkv", 0, 1024),
            ],
        );
        let (batch, total) =
            scan_external_sqlite_snapshot("valid.db", dir.path(), "acc-1", None).unwrap();
        assert_eq!(batch.len(), 1);
        assert_eq!(total, 2);
        assert_eq!(batch[0].0.drive_id, "td-1");
        assert_eq!(batch[0].0.account_id, "acc-1");
        assert_eq!(batch[0].0.total_nodes, 2);
        assert_eq!(batch[0].1.len(), 2);
        assert_eq!(
            batch[0].1[0].mime_type,
            "application/vnd.google-apps.folder"
        );
        assert_eq!(batch[0].1[1].mime_type, "application/octet-stream");

        let dup_db = dir.path().join("dup.db");
        create_snapshot_db(
            &dup_db,
            &[("td-1", "Movies", "t1"), ("td-1", "Dup", "t2")],
            &[],
        );
        assert!(scan_external_sqlite_snapshot("dup.db", dir.path(), "acc-1", None).is_err());

        let bad_drive_db = dir.path().join("bad_drive.db");
        create_snapshot_db(&bad_drive_db, &[("td-1", "..", "t1")], &[]);
        assert!(scan_external_sqlite_snapshot("bad_drive.db", dir.path(), "acc-1", None).is_err());

        let bad_node_db = dir.path().join("bad_node.db");
        create_snapshot_db(
            &bad_node_db,
            &[("td-1", "Movies", "t1")],
            &[("n1", "td-1", "td-1", "bad\0file.mkv", 0, 10)],
        );
        assert!(scan_external_sqlite_snapshot("bad_node.db", dir.path(), "acc-1", None).is_err());

        let view_db = dir.path().join("view_attack.db");
        {
            let conn = rusqlite::Connection::open(&view_db).unwrap();
            conn.execute_batch(
                "CREATE TABLE gd_drives (drive_id TEXT, drive_name TEXT, start_page_token TEXT);
                 CREATE VIEW gd_nodes AS SELECT 'n1' AS id, 'td-1' AS drive_id, 'td-1' AS parent_id, 'a.mkv' AS name, 0 AS is_dir, 1 AS size;",
            )
            .unwrap();
        }
        assert!(
            scan_external_sqlite_snapshot("view_attack.db", dir.path(), "acc-1", None).is_err()
        );

        let blank_id_db = dir.path().join("blank_id.db");
        create_snapshot_db(
            &blank_id_db,
            &[("td-1", "Movies", "t1")],
            &[("   ", "td-1", "td-1", "ok.mkv", 0, 10)],
        );
        assert!(scan_external_sqlite_snapshot("blank_id.db", dir.path(), "acc-1", None).is_err());
    }
}
