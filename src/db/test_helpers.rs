use super::*;

pub(in crate::db) fn sample_drive(id: &str, name: &str) -> DriveRecord {
    DriveRecord {
        drive_id: id.to_string(),
        account_id: "acc1".to_string(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".to_string(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: name.to_string(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok1".to_string(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    }
}

pub(in crate::db) fn sample_node(
    id: &str,
    drive_id: &str,
    parent_id: &str,
    name: &str,
    is_dir: bool,
) -> CloudNode {
    CloudNode {
        id: id.to_string(),
        drive_id: drive_id.to_string(),
        parent_id: parent_id.to_string(),
        name: name.to_string(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".to_string()
        } else {
            "video/x-matroska".to_string()
        },
        is_dir,
        size: if is_dir { 0 } else { 1024 },
        md5_checksum: String::new(),
        modified_time: 1000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

pub(in crate::db) fn assert_fts5_integrity(db: &BlockingReadDb) {
    let conn = db.inner.writer.lock();
    conn.execute(
        "INSERT INTO gd_nodes_fts(gd_nodes_fts) VALUES('integrity-check')",
        [],
    )
    .expect("FTS5 integrity-check must succeed");
}

pub(in crate::db) fn assert_fts5_triggers_present(db: &BlockingReadDb) {
    let conn = db.inner.writer.lock();
    let mut stmt = conn
        .prepare(
            "SELECT name FROM sqlite_master
             WHERE type = 'trigger'
               AND name IN ('gd_nodes_fts_ai', 'gd_nodes_fts_ad', 'gd_nodes_fts_au')
             ORDER BY name ASC",
        )
        .unwrap();
    let names: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(
        names,
        vec!["gd_nodes_fts_ad", "gd_nodes_fts_ai", "gd_nodes_fts_au"],
        "all three FTS5 triggers must exist in sqlite_master"
    );
}

pub(in crate::db) fn make_bulk_nodes(drive_id: &str, prefix: &str, count: usize) -> Vec<CloudNode> {
    let dir_id = format!("{}_dir", drive_id);
    let mut nodes = Vec::with_capacity(count);
    nodes.push(sample_node(&dir_id, drive_id, drive_id, "BulkSeason", true));
    for i in 1..count {
        nodes.push(sample_node(
            &format!("{}_f_{}", drive_id, i),
            drive_id,
            &dir_id,
            &format!("{}Episode_{:04}.mkv", prefix, i),
            false,
        ));
    }
    nodes
}
