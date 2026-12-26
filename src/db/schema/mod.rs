mod backfill;
mod ddl;
mod fts5;
mod migrations;

#[cfg(test)]
pub(super) use fts5::GD_NODES_FTS5_DIRTY_KV_KEY;
pub(super) use fts5::{
    should_use_bulk_fts5_rebuild_for_delete, should_use_bulk_fts5_rebuild_for_replace,
    DROP_GD_NODES_FTS5_TRIGGERS_SQL, GD_NODES_FTS5_TRIGGERS_SQL,
};
#[cfg(test)]
pub(super) use migrations::{SchemaMigration, SCHEMA_VERSION};

#[cfg(test)]
mod tests;
