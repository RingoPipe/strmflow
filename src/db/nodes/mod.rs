mod async_api;
mod crud;
mod paths;
mod self_uploads;
mod subtree;

use crate::models::CloudNode;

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
