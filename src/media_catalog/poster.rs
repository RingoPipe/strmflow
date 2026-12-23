use crate::engine::SyncCoordinator;
use crate::integrations::{fetch_tmdb_cover_bytes, read_local_cover_with_guard};
use crate::models::{resolve_effective_tmdb_api_key, AppConfig};
use std::path::Path;
use std::time::Duration;

pub async fn resolve_catalog_poster_bytes(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    task_id: &str,
    rel_path: &str,
    tmdb_id: Option<i64>,
) -> Option<(Vec<u8>, &'static str)> {
    if !task_id.trim().is_empty() && !rel_path.trim().is_empty() {
        if let Ok(Some(task)) = coord.db.get_task(task_id).await {
            let root = task.strm_output_dir.trim();
            if !root.is_empty() {
                if let Ok(joined) = SyncCoordinator::join_rel(Path::new(root), rel_path) {
                    let roots = vec![root.to_string()];
                    let item_path = joined.to_string_lossy().to_string();
                    if let Some(local_bytes) = read_local_cover_with_guard(
                        item_path,
                        roots,
                        false,
                        Some(coord.blocking_fs_semaphore()),
                        Duration::from_secs(2),
                    )
                    .await
                    {
                        return Some(local_bytes);
                    }
                }
            }
        }
    }

    if let Some(tid) = tmdb_id.filter(|&id| id > 0) {
        let api_key = resolve_effective_tmdb_api_key(cfg);
        if !api_key.is_empty() {
            let http = if cfg.strm_defaults.tmdb_use_google_proxy {
                coord.gdrive.get_client()
            } else {
                coord.dispatcher.lan_client.clone()
            };
            return fetch_tmdb_cover_bytes(
                &coord.dispatcher,
                &http,
                api_key,
                "tv",
                &tid.to_string(),
                false,
            )
            .await;
        }
    }
    None
}
