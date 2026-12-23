#![warn(clippy::too_many_lines)]

mod batch;
mod cached;
mod single;

use super::AncestorRow;

pub(super) const ANCESTOR_NODE_SQL: &str =
    "SELECT id, drive_id, parent_id, name, trashed FROM gd_nodes WHERE id = ?1";

pub(super) fn map_ancestor_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<AncestorRow> {
    Ok((
        r.get::<_, String>(0)?,
        r.get::<_, String>(1)?,
        r.get::<_, String>(2)?,
        r.get::<_, String>(3)?,
        r.get::<_, i64>(4)? != 0,
    ))
}
