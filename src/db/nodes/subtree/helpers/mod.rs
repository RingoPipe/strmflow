mod children;
mod descendants;
mod segment;
mod sql;

pub(super) use children::{
    find_folder_child_with_windows_fallback, query_direct_children_for_parents,
    query_matching_children_for_parents,
};
pub(super) use descendants::query_active_descendants_for_dirs;
#[allow(unused_imports)]
pub(super) use segment::segment_needs_sanitize_fallback;
pub(super) use segment::{node_name_matches_segment, segment_needs_sanitize_fallback_with_mode};
pub(super) use sql::{FIND_FOLDER_CHILD_EXACT_SQL, FIND_FOLDER_CHILD_WITH_SLASH_FALLBACK_SQL};
