use crate::db::Database;
use crate::path_utils::{sanitize_windows_local_segment, segment_needs_windows_sanitize_fallback};

pub(in super::super) fn segment_needs_sanitize_fallback(seg: &str) -> bool {
    segment_needs_sanitize_fallback_with_mode(seg, cfg!(windows))
}

pub(in super::super) fn segment_needs_sanitize_fallback_with_mode(
    seg: &str,
    windows_fallback: bool,
) -> bool {
    seg == "_"
        || seg.contains(['\u{FF0F}', '\u{FF3C}', '\u{FF0E}'])
        || (windows_fallback && segment_needs_windows_sanitize_fallback(seg))
}

pub(in super::super) fn node_name_matches_segment(
    node_name: &str,
    seg: &str,
    windows_fallback: bool,
) -> bool {
    if node_name == seg {
        return true;
    }
    let drive_sanitized = Database::sanitize_drive_segment(node_name);
    if drive_sanitized == seg {
        return true;
    }
    windows_fallback && sanitize_windows_local_segment(&drive_sanitized) == seg
}
