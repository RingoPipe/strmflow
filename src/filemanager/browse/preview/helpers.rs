use crate::filemanager::types::FmPreviewResp;
use crate::strm::file_ext_lower;

pub(super) const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
pub(super) const MAX_RAW_BYTES: u64 = 32 * 1024 * 1024;
pub(super) const RAW_STREAM_CHUNK_BYTES: usize = 64 * 1024;

pub(super) fn is_text_previewable(media_kind: &str, ext: &str) -> bool {
    media_kind == "strm" || media_kind == "text" || media_kind == "subtitle" || ext == ".svg"
}

pub(super) fn empty_preview_resp(
    name: String,
    path: String,
    preview_kind: &str,
    ext: String,
    size: i64,
) -> FmPreviewResp {
    FmPreviewResp {
        name,
        path,
        preview_kind: preview_kind.into(),
        ext,
        size,
        editable: false,
        content: String::new(),
        strm_target_exists: None,
        strm_target_note: None,
    }
}

pub(super) fn guess_raw_content_type(name: &str) -> String {
    match file_ext_lower(name).as_str() {
        ".jpg" | ".jpeg" => "image/jpeg",
        ".png" => "image/png",
        ".webp" => "image/webp",
        ".gif" => "image/gif",
        _ => "application/octet-stream",
    }
    .to_string()
}
