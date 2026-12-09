use super::super::*;
use std::collections::HashSet;

#[test]
fn test_plan_rclone_refreshes_folder_move_does_not_recurse_library_root() {
    let shared = vec![RegexMappingRule {
        regex: "^/pilipili2/(.*)$".into(),
        replacement: "/$1".into(),
    }];
    let target = RcloneTarget {
        id: "rc1".into(),
        name: "r1".into(),
        enabled: true,
        host: "http://127.0.0.1:5572".into(),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 30,
        wait_sync: true,
        regex_mappings: vec![],
        mappings: vec![],
    };
    let hints = vec![
        RcloneRefreshHint {
            path: "/pilipili2/Aniup/Show (2026)".into(),
            is_dir: true,
            is_deleted: true,
        },
        RcloneRefreshHint {
            path: "/pilipili2/Anime/Show (2026)".into(),
            is_dir: true,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: "/pilipili2/Anime/Show (2026)/Season 1/E01.mkv".into(),
            is_dir: false,
            is_deleted: false,
        },
    ];

    let plan = IntegrationDispatcher::plan_rclone_refreshes(&shared, &target, &hints);
    assert_eq!(
        plan,
        vec![
            ("Anime".to_string(), false),
            ("Anime/Show (2026)".to_string(), true),
            ("Aniup".to_string(), false),
        ]
    );
}

#[test]
fn test_optimize_downstream_events_folder_move_prunes_children_and_metadata() {
    let protected = vec![
        "/Media/strm/Aniup".to_string(),
        "/Media/strm/Anime".to_string(),
    ];
    let mut events = vec![
        DownstreamChangeEvent {
            action: "delete".into(),
            media_kind: "folder".into(),
            is_dir: true,
            cloud_rel_path: "/pilipili2/Aniup/Show (2026)".into(),
            local_path: "/Media/strm/Aniup/Show (2026)".into(),
            file_size: 0,
        },
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "folder".into(),
            is_dir: true,
            cloud_rel_path: "/pilipili2/Anime/Show (2026)".into(),
            local_path: "/Media/strm/Anime/Show (2026)".into(),
            file_size: 0,
        },
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "metadata".into(),
            is_dir: false,
            cloud_rel_path: "/pilipili2/Anime/Show (2026)/poster.jpg".into(),
            local_path: "/Media/strm/Anime/Show (2026)/poster.jpg".into(),
            file_size: 1024,
        },
    ];
    for i in 1..=84 {
        events.push(DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: format!("/pilipili2/Anime/Show (2026)/Season 1/E{:02}.mkv", i),
            local_path: format!("/Media/strm/Anime/Show (2026)/Season 1/E{:02}.strm", i),
            file_size: 1000,
        });
    }

    let opt = optimize_downstream_events(&events, &protected);
    assert_eq!(opt.len(), 2);
    assert_eq!(opt[0].action, "delete");
    assert!(opt[0].is_dir);
    assert_eq!(opt[0].local_path, "/Media/strm/Aniup/Show (2026)");
    assert_eq!(opt[1].action, "create");
    assert!(opt[1].is_dir);
    assert_eq!(opt[1].local_path, "/Media/strm/Anime/Show (2026)");
}

#[test]
fn test_optimize_downstream_events_bulk_rename_collapses_creates_never_deletes() {
    let protected = vec![
        "/Media/strm/Anime".to_string(),
        "/pilipili2/Anime".to_string(),
    ];
    let mut events = Vec::new();
    for i in 1..=12 {
        events.push(DownstreamChangeEvent {
            action: "delete".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: format!("/pilipili2/Anime/Show/Season 1/E{:02}_old.mkv", i),
            local_path: format!("/Media/strm/Anime/Show/Season 1/E{:02}_old.strm", i),
            file_size: 0,
        });
        events.push(DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: format!("/pilipili2/Anime/Show/Season 1/E{:02}_new.mkv", i),
            local_path: format!("/Media/strm/Anime/Show/Season 1/E{:02}_new.strm", i),
            file_size: 1000,
        });
    }
    // Sibling metadata in same dir should be suppressed; standalone metadata in another dir kept
    events.push(DownstreamChangeEvent {
        action: "create".into(),
        media_kind: "metadata".into(),
        is_dir: false,
        cloud_rel_path: "/pilipili2/Anime/Show/Season 1/season.nfo".into(),
        local_path: "/Media/strm/Anime/Show/Season 1/season.nfo".into(),
        file_size: 200,
    });
    events.push(DownstreamChangeEvent {
        action: "create".into(),
        media_kind: "metadata".into(),
        is_dir: false,
        cloud_rel_path: "/pilipili2/Anime/OtherShow/poster.jpg".into(),
        local_path: "/Media/strm/Anime/OtherShow/poster.jpg".into(),
        file_size: 500,
    });

    let opt = optimize_downstream_events(&events, &protected);
    // 12 individual deletes + 1 collapsed Season 1 create + 1 standalone OtherShow poster.jpg = 14
    assert_eq!(opt.len(), 14);
    assert_eq!(
        opt.iter()
            .filter(|e| e.action == "delete" && !e.is_dir)
            .count(),
        12
    );
    assert!(opt.iter().any(|e| e.action == "create"
        && e.is_dir
        && e.local_path == "/Media/strm/Anime/Show/Season 1"));
    assert!(opt
        .iter()
        .any(|e| e.media_kind == "metadata"
            && e.local_path == "/Media/strm/Anime/OtherShow/poster.jpg"));
}

#[test]
fn test_optimize_downstream_events_never_collapses_protected_library_root() {
    let protected = vec![
        "/Media/strm/Movies".to_string(),
        "/pilipili2/Movies".to_string(),
    ];
    let events: Vec<_> = (1..=4)
        .map(|i| DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: format!("/pilipili2/Movies/Movie{}.mkv", i),
            local_path: format!("/Media/strm/Movies/Movie{}.strm", i),
            file_size: 1000,
        })
        .collect();

    let opt = optimize_downstream_events(&events, &protected);
    assert_eq!(opt.len(), 4);
    assert!(opt.iter().all(|e| !e.is_dir));
}

#[test]
fn test_optimize_deep_refresh_paths_and_cd2_compat_payload() {
    let protected = vec!["/Media/strm/Anime".to_string()];
    let paths: HashSet<String> = (1..=4)
        .map(|i| format!("/Media/strm/Anime/Show/Season 1/E{:02}.strm", i))
        .collect();
    let deep = optimize_deep_refresh_paths(&paths, &protected);
    assert_eq!(deep, vec!["/Media/strm/Anime/Show/Season 1".to_string()]);

    let evs = vec![DownstreamChangeEvent {
        action: "create".into(),
        media_kind: "folder".into(),
        is_dir: true,
        cloud_rel_path: "/Anime/Show (2026)".into(),
        local_path: "/Media/strm/Anime/Show (2026)".into(),
        file_size: 0,
    }];
    let payload = IntegrationDispatcher::build_clouddrive2_compat_payload(&evs).unwrap();
    assert_eq!(payload["data"][0]["is_dir"], serde_json::json!(true));
    assert!(payload["event_time"].as_str().unwrap_or("").len() >= 10);
    assert!(payload["send_time"].as_str().unwrap_or("").len() >= 10);
}

#[test]
fn test_rclone_and_alist_mapping_match_shallow_root_guard_and_cap() {
    let shared = vec![RegexMappingRule {
        regex: "^/gdshare0301/EMBY/(.*)$".into(),
        replacement: "/$1".into(),
    }];
    let rc = RcloneTarget {
        id: "rc1".into(),
        name: "r1".into(),
        enabled: true,
        host: "http://127.0.0.1:5572".into(),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 30,
        wait_sync: true,
        regex_mappings: vec![],
        mappings: vec![],
    };
    let hints = vec![
        // Foreign drive path should be ignored because mapping did not match
        RcloneRefreshHint {
            path: "/other_drive/Movie/Ignored.mkv".into(),
            is_dir: false,
            is_deleted: false,
        },
        // Shallow top-level library root directory must stay non-recursive
        RcloneRefreshHint {
            path: "/gdshare0301/EMBY/Anime".into(),
            is_dir: true,
            is_deleted: false,
        },
        // Deep show directory still refreshes recursively
        RcloneRefreshHint {
            path: "/gdshare0301/EMBY/Movie/Demo (2026)".into(),
            is_dir: true,
            is_deleted: false,
        },
    ];
    let plan = IntegrationDispatcher::plan_rclone_refreshes(&shared, &rc, &hints);
    assert!(!plan.iter().any(|(d, _)| d.contains("other_drive")));
    assert!(plan.contains(&("Anime".to_string(), false)));
    assert!(plan.contains(&("Movie/Demo (2026)".to_string(), true)));

    // Cap check: 80 scattered dirs must be capped to <= MAX_RCLONE_REFRESH_DIRS
    let storm_hints: Vec<_> = (0..80)
        .map(|i| RcloneRefreshHint {
            path: format!("/gdshare0301/EMBY/Group{}/Show{}/E01.mkv", i / 2, i),
            is_dir: false,
            is_deleted: false,
        })
        .collect();
    let storm_plan = IntegrationDispatcher::plan_rclone_refreshes(&shared, &rc, &storm_hints);
    assert!(storm_plan.len() <= IntegrationDispatcher::MAX_RCLONE_REFRESH_DIRS);

    // Alist skips unmatched paths and refreshes both parent + self for directory changes
    let alist = AlistTarget {
        id: "a1".into(),
        name: "alist".into(),
        enabled: true,
        host: "http://127.0.0.1:5244".into(),
        token: String::new(),
        timeout_seconds: 30,
        regex_mappings: vec![RegexMappingRule {
            regex: "^/gdshare0301/EMBY/(.*)$".into(),
            replacement: "/gd/$1".into(),
        }],
        mappings: vec![],
    };
    let alist_dirs = IntegrationDispatcher::plan_alist_refreshes(
        &alist,
        &[
            ("/other_drive/Anime/Skip.mkv".into(), false),
            ("/gdshare0301/EMBY/Anime/Show (2026)".into(), true),
        ],
    );
    assert_eq!(
        alist_dirs,
        vec!["/gd/Anime".to_string(), "/gd/Anime/Show (2026)".to_string()]
    );
}
