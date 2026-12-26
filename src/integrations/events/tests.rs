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

#[test]
fn collapse_bulk_creates_threshold_boundary_two_vs_three() {
    let protected = build_protected_set(&["/Media".to_string()]);
    let two_files = vec![
        mk_event("create", "strm", false, "S1/ep1.strm", "/Media/S1/ep1.strm"),
        mk_event("create", "strm", false, "S1/ep2.strm", "/Media/S1/ep2.strm"),
    ];
    let out_two = collapse_bulk_creates(two_files, &protected);
    assert_eq!(out_two.len(), 2);
    assert!(out_two.iter().all(|e| !e.is_dir));

    let three_files = vec![
        mk_event("create", "strm", false, "", "/Media/S1/ep1.strm"),
        mk_event("create", "strm", false, "", "/Media/S1/ep2.strm"),
        mk_event("create", "strm", false, "", "/Media/S1/ep3.strm"),
    ];
    let out_three = collapse_bulk_creates(three_files, &protected);
    assert_eq!(out_three.len(), 1);
    assert!(out_three[0].is_dir);
    assert_eq!(out_three[0].media_kind, "folder");
    assert_eq!(out_three[0].local_path, "/Media/S1");
    assert_eq!(out_three[0].cloud_rel_path, "");
}

#[test]
fn prune_covered_ancestors_preserves_similar_prefix_siblings() {
    let events = vec![
        mk_event("create", "folder", true, "Show", "/Media/Show"),
        mk_event("create", "folder", true, "", ""),
        mk_event(
            "create",
            "strm",
            false,
            "Show/ep1.strm",
            "/Media/Show/ep1.strm",
        ),
        mk_event(
            "create",
            "strm",
            false,
            "Show2/ep1.strm",
            "/Media/Show2/ep1.strm",
        ),
    ];
    let pruned = super::collapse::prune_covered_ancestors(events);
    let paths: Vec<&str> = pruned.iter().map(|e| e.local_path.as_str()).collect();
    assert_eq!(paths, vec!["/Media/Show", "", "/Media/Show2/ep1.strm"]);
}

#[test]
fn optimize_downstream_events_never_collapses_individual_deletes() {
    let events = vec![
        mk_event("delete", "strm", false, "S1/ep1.strm", "/Media/S1/ep1.strm"),
        mk_event("delete", "strm", false, "S1/ep2.strm", "/Media/S1/ep2.strm"),
        mk_event("delete", "strm", false, "S1/ep3.strm", "/Media/S1/ep3.strm"),
        mk_event(
            "create",
            "metadata",
            false,
            "Alone/poster.jpg",
            "/Media/Alone/poster.jpg",
        ),
    ];
    let out = optimize_downstream_events(&events, &["/Media".to_string()]);
    let deletes: Vec<&DownstreamChangeEvent> =
        out.iter().filter(|e| e.action == "delete").collect();
    assert_eq!(deletes.len(), 3);
    assert!(deletes.iter().all(|e| !e.is_dir));
    assert!(out
        .iter()
        .any(|e| e.action == "create" && e.local_path == "/Media/Alone/poster.jpg"));
}

#[test]
fn optimize_deep_refresh_paths_respects_protected_root_and_normalizes_backslashes() {
    let paths: HashSet<String> = [
        r"\Media\ep1.strm",
        r"\Media\ep2.strm",
        r"\Media\ep3.strm",
        r"\Media\Show\ep1.strm",
        r"\Media\Show\ep2.strm",
    ]
    .into_iter()
    .map(String::from)
    .collect();

    let kept = optimize_deep_refresh_paths(&paths, &["/Media/".to_string()]);
    assert_eq!(
        kept,
        vec![
            "/Media/ep1.strm",
            "/Media/ep2.strm",
            "/Media/ep3.strm",
            "/Media/Show/ep1.strm",
            "/Media/Show/ep2.strm",
        ]
    );
}

#[test]
fn optimize_downstream_events_handles_empty_input() {
    assert!(optimize_downstream_events(&[], &[]).is_empty());
    assert!(optimize_deep_refresh_paths(&HashSet::new(), &[]).is_empty());
}

#[test]
fn dedup_events_preserves_existing_dir_and_cloud_path_and_normalizes_backslashes() {
    let events = vec![
        mk_event(
            "create",
            "folder",
            true,
            r"Show\Season 1\",
            r"\Media\Show\Season 1\",
        ),
        mk_event(
            "create",
            "strm",
            false,
            "Other/Path",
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
fn suppress_sibling_metadata_keeps_folder_metadata_and_unrelated_dirs() {
    let events = vec![
        mk_event("create", "strm", false, "A/ep1.strm", "/Media/A/ep1.strm"),
        mk_event("create", "metadata", false, "A/ep1.nfo", "/Media/A/ep1.nfo"),
        mk_event(
            "create",
            "metadata",
            true,
            "A/extrafanart",
            "/Media/A/extrafanart",
        ),
        mk_event(
            "create",
            "metadata",
            false,
            "B/poster.jpg",
            "/Media/B/poster.jpg",
        ),
    ];
    let out = optimize_downstream_events(&events, &["/Media".to_string()]);
    let paths: Vec<&str> = out.iter().map(|e| e.local_path.as_str()).collect();
    assert!(paths.contains(&"/Media/A/ep1.strm"));
    assert!(paths.contains(&"/Media/A/extrafanart"));
    assert!(paths.contains(&"/Media/B/poster.jpg"));
    assert!(!paths.contains(&"/Media/A/ep1.nfo"));
}

#[test]
fn collapse_bulk_creates_preserves_cloud_parent_and_dedups_existing_folder() {
    let protected = build_protected_set(&["/Media".to_string()]);
    let creates = vec![
        mk_event("create", "folder", true, "Show/S1", "/Media/Show/S1"),
        mk_event(
            "create",
            "strm",
            false,
            "Show/S1/ep1.strm",
            "/Media/Show/S1/ep1.strm",
        ),
        mk_event(
            "create",
            "strm",
            false,
            "Show/S1/ep2.strm",
            "/Media/Show/S1/ep2.strm",
        ),
        mk_event(
            "create",
            "strm",
            false,
            "Show/S1/ep3.strm",
            "/Media/Show/S1/ep3.strm",
        ),
        mk_event(
            "create",
            "strm",
            false,
            "Show/S2/ep1.strm",
            "/Media/Show/S2/ep1.strm",
        ),
        mk_event(
            "create",
            "strm",
            false,
            "Show/S2/ep2.strm",
            "/Media/Show/S2/ep2.strm",
        ),
        mk_event(
            "create",
            "strm",
            false,
            "Show/S2/ep3.strm",
            "/Media/Show/S2/ep3.strm",
        ),
    ];
    let out = collapse_bulk_creates(creates, &protected);
    assert_eq!(out.len(), 2);
    assert!(out.iter().all(|e| e.is_dir));
    assert_eq!(out[0].local_path, "/Media/Show/S1");
    assert_eq!(out[1].local_path, "/Media/Show/S2");
    assert_eq!(out[1].cloud_rel_path, "Show/S2");
}

#[test]
fn optimize_deep_refresh_paths_dedups_before_counting_collapse_threshold() {
    let paths: HashSet<String> = [
        "/Media/Show/ep1.strm",
        "/Media/Show/ep1.strm/",
        r"\Media\Show\ep1.strm",
        "/Media/Show/ep2.strm",
    ]
    .into_iter()
    .map(String::from)
    .collect();

    let kept = optimize_deep_refresh_paths(&paths, &["/Media".to_string()]);
    assert_eq!(
        kept,
        vec![
            "/Media/Show/ep1.strm".to_string(),
            "/Media/Show/ep2.strm".to_string(),
        ]
    );

    // When "/" is explicitly present, it covers all descendant paths.
    let mut with_root = paths;
    with_root.insert("/".to_string());
    assert_eq!(
        optimize_deep_refresh_paths(&with_root, &["/Media".to_string()]),
        vec!["/".to_string()]
    );
}
