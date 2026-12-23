use super::collapse::collapse_bulk_creates;
use super::downstream::dedup_events;
use super::protected::build_protected_set;
use super::{optimize_deep_refresh_paths, optimize_downstream_events};
use crate::models::DownstreamChangeEvent;
use std::collections::HashSet;

fn mk_event(
    action: &str,
    media_kind: &str,
    is_dir: bool,
    cloud_rel_path: &str,
    local_path: &str,
) -> DownstreamChangeEvent {
    DownstreamChangeEvent {
        action: action.to_string(),
        media_kind: media_kind.to_string(),
        is_dir,
        cloud_rel_path: cloud_rel_path.to_string(),
        local_path: local_path.to_string(),
        file_size: 0,
    }
}

#[test]
fn build_protected_set_normalizes_roots_and_includes_defaults() {
    let set = build_protected_set(&[
        "/Media/Movies/".to_string(),
        "".to_string(),
        "\\Media\\Shows\\".to_string(),
    ]);
    assert!(set.contains(""));
    assert!(set.contains("/"));
    assert!(set.contains("/Media/Movies"));
    assert!(set.contains("/Media/Shows"));
}

#[test]
fn dedup_events_promotes_dir_flag_and_backfills_cloud_path() {
    let events = vec![
        mk_event("create", "strm", false, "", "/Media/Show/Season 1/"),
        mk_event(
            "create",
            "folder",
            true,
            "Show/Season 1",
            "/Media/Show/Season 1",
        ),
    ];
    let deduped = dedup_events(&events);
    assert_eq!(deduped.len(), 1);
    assert!(deduped[0].is_dir);
    assert_eq!(deduped[0].media_kind, "folder");
    assert_eq!(deduped[0].cloud_rel_path, "Show/Season 1");
    assert_eq!(deduped[0].local_path, "/Media/Show/Season 1");
}

#[test]
fn collapse_bulk_creates_respects_protected_cloud_parent() {
    let protected = build_protected_set(&["ProtectedCloud".to_string()]);
    let creates = vec![
        mk_event(
            "create",
            "strm",
            false,
            "ProtectedCloud/ep1.strm",
            "/Media/Season1/ep1.strm",
        ),
        mk_event(
            "create",
            "strm",
            false,
            "ProtectedCloud/ep2.strm",
            "/Media/Season1/ep2.strm",
        ),
        mk_event(
            "create",
            "strm",
            false,
            "ProtectedCloud/ep3.strm",
            "/Media/Season1/ep3.strm",
        ),
    ];
    let out = collapse_bulk_creates(creates, &protected);
    assert_eq!(out.len(), 3);
    assert!(out.iter().all(|e| !e.is_dir));
}

#[test]
fn optimize_downstream_events_orders_deletes_creates_then_others() {
    let events = vec![
        mk_event("upgrade", "strm", false, "M/a.strm", "/Media/M/a.strm"),
        mk_event("create", "metadata", false, "M/a.nfo", "/Media/M/a.nfo"),
        mk_event("create", "strm", false, "N/b.strm", "/Media/N/b.strm"),
        mk_event("delete", "strm", false, "D/c.strm", "/Media/D/c.strm"),
    ];
    let out = optimize_downstream_events(&events, &["/Media".to_string()]);
    let actions: Vec<&str> = out.iter().map(|e| e.action.as_str()).collect();
    assert_eq!(actions, vec!["delete", "create", "upgrade"]);
    assert_eq!(out[1].local_path, "/Media/N/b.strm");
}

#[test]
fn optimize_deep_refresh_paths_collapses_siblings_and_prunes_descendants() {
    let paths: HashSet<String> = [
        "/Media/Show/S01/ep1.strm",
        "/Media/Show/S01/ep2.strm",
        "/Media/Show/S01/ep3.strm",
        "/Media/Show/S01/Sub/ep4.strm",
        "",
    ]
    .into_iter()
    .map(String::from)
    .collect();

    let kept = optimize_deep_refresh_paths(&paths, &["/Media".to_string()]);
    assert_eq!(kept, vec!["/Media/Show/S01".to_string()]);
}
