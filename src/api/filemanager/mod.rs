mod archive_tokens;
mod downloads;
mod entries;
mod roots;
mod sync_ops;

use super::ApiState;
use axum::{
    extract::Extension,
    routing::{delete, get, post, put},
    Router,
};
use std::sync::Arc;

pub use archive_tokens::{
    ArchiveTokenStore, DEFAULT_ARCHIVE_TOKEN_CAPACITY, DEFAULT_ARCHIVE_TOKEN_TTL,
};

#[cfg(test)]
use downloads::{build_attachment_disposition, is_safe_raster_image_content_type};
#[cfg(test)]
use std::time::{Duration, Instant};
#[cfg(test)]
use uuid::Uuid;

pub(super) fn router(archive_tokens: Arc<ArchiveTokenStore>) -> Router<ApiState> {
    Router::new()
        .route("/fm/media", get(roots::fm_list_media))
        .route("/fm/roots", post(roots::fm_add_root))
        .route("/fm/roots/init", post(roots::fm_init_root))
        .route("/fm/roots/:id", delete(roots::fm_delete_root))
        .route("/fm/list", get(entries::fm_list_dir))
        .route("/fm/search", get(entries::fm_search))
        .route("/fm/mkdir", post(entries::fm_mkdir))
        .route("/fm/rename", post(entries::fm_rename))
        .route(
            "/fm/batch-rename/preview",
            post(entries::fm_batch_rename_preview),
        )
        .route(
            "/fm/batch-rename/execute",
            post(entries::fm_batch_rename_execute),
        )
        .route("/fm/delete", post(entries::fm_delete))
        .route("/fm/copy", post(entries::fm_copy))
        .route("/fm/move", post(entries::fm_move))
        .route("/fm/move/inspect", post(entries::fm_move_inspect))
        .route("/fm/preview", get(entries::fm_preview))
        .route("/fm/file-content", put(entries::fm_save_content))
        .route("/fm/raw", get(downloads::fm_raw_file))
        .route("/fm/download", get(downloads::fm_download_file))
        .route(
            "/fm/download-archive/prepare",
            post(downloads::fm_prepare_archive),
        )
        .route(
            "/fm/download-archive/:token",
            get(downloads::fm_download_archive),
        )
        .route("/fm/sync", post(sync_ops::fm_sync_selected))
        .route("/fm/generate-strm", post(sync_ops::fm_sync_selected))
        .route("/fm/compare-strm", post(sync_ops::fm_compare_strm))
        .route("/fm/notify-refresh", post(sync_ops::fm_notify_refresh))
        .route("/fm/local-organize", post(sync_ops::fm_local_organize))
        .layer(Extension(archive_tokens))
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "../tests/filemanager/mod.rs"]
mod tests;
