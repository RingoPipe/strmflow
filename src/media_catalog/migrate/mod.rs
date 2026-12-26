mod context;
mod metadata;
mod transfer;
mod version;

#[cfg(test)]
pub(super) use metadata::{
    copy_season_shared_metadata_non_destructive, copy_show_root_metadata_non_destructive,
};
#[cfg(test)]
pub(super) use transfer::apply_transfer_result;

use super::types::{MediaCatalogMigrateReq, MediaCatalogMigrateResp};
use crate::engine::SyncCoordinator;
use crate::models::MediaMigrationGranularity;
use anyhow::Result;
use context::prepare_migration_context;
use transfer::{migrate_season_item, migrate_series_item};
use version::migrate_version_item;

pub async fn execute_catalog_migration(
    coord: &SyncCoordinator,
    req: &MediaCatalogMigrateReq,
) -> Result<MediaCatalogMigrateResp> {
    if req.items.is_empty() {
        return Ok(MediaCatalogMigrateResp::default());
    }
    let ctx = prepare_migration_context(coord, req).await?;

    let mut out = MediaCatalogMigrateResp::default();
    for item in &req.items {
        let fid = item.folder_id.trim();
        if fid.is_empty() {
            continue;
        }
        let show_node_opt = {
            let id_owned = fid.to_string();
            coord
                .db
                .run_blocking(move |db| db.get_node(&id_owned))
                .await?
        };
        let Some(show_node) = show_node_opt else {
            out.errors.push(format!("源目录节点不存在: {}", fid));
            continue;
        };

        match item.granularity {
            MediaMigrationGranularity::Series => {
                migrate_series_item(&ctx, &show_node, &mut out).await;
            }
            MediaMigrationGranularity::Season => {
                migrate_season_item(&ctx, item, &show_node, &mut out).await;
            }
            MediaMigrationGranularity::Version => {
                migrate_version_item(&ctx, item, &show_node, &mut out).await;
            }
        }
    }

    Ok(out)
}
