mod async_api;
mod crud;
mod paths;
mod self_uploads;
mod subtree;

pub use crud::{CloudTransferDbBatch, IncrementalCommitSideEffects, IncrementalDeleteEvent};
pub use self_uploads::DEFAULT_SELF_UPLOAD_TTL_SECS;

use crate::models::CloudNode;
use std::fmt::Write as _;

pub(in crate::db::nodes) fn build_in_placeholders(start_index: usize, count: usize) -> String {
    let mut out = String::with_capacity(count.saturating_mul(6));
    for offset in 0..count {
        if offset > 0 {
            out.push_str(", ");
        }
        let _ = write!(&mut out, "?{}", start_index.saturating_add(offset));
    }
    out
}

pub(in crate::db) const UPSERT_GD_NODE_SQL: &str = "INSERT INTO gd_nodes
 (id, drive_id, parent_id, name, mime_type, is_dir, size, md5_checksum,
  modified_time, shortcut_target_id, shortcut_target_mime, trashed)
 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
 ON CONFLICT(id) DO UPDATE SET
   drive_id=excluded.drive_id,
   parent_id=excluded.parent_id,
   name=excluded.name,
   mime_type=excluded.mime_type,
   is_dir=excluded.is_dir,
   size=excluded.size,
   md5_checksum=excluded.md5_checksum,
   modified_time=excluded.modified_time,
   shortcut_target_id=excluded.shortcut_target_id,
   shortcut_target_mime=excluded.shortcut_target_mime,
   trashed=excluded.trashed";

pub(super) type AncestorRow = (String, String, String, String, bool);

pub(super) fn map_cloud_node_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CloudNode> {
    Ok(CloudNode {
        id: r.get(0)?,
        drive_id: r.get(1)?,
        parent_id: r.get(2)?,
        name: r.get(3)?,
        mime_type: r.get(4)?,
        is_dir: r.get::<_, i64>(5)? != 0,
        size: r.get(6)?,
        md5_checksum: r.get(7)?,
        modified_time: r.get(8)?,
        shortcut_target_id: r.get(9)?,
        shortcut_target_mime: r.get(10)?,
        trashed: r.get::<_, i64>(11)? != 0,
    })
}
