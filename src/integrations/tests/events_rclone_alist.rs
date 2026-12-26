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

#[tokio::test]
async fn test_notify_rclone_concurrent_bounded_and_deterministic_order() {
    use axum::{http::StatusCode, routing::post, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    let target_count = IntegrationDispatcher::MAX_CONCURRENT_RCLONE_TARGETS + 2;
    let hits = Arc::new(AtomicUsize::new(0));
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let mut targets = Vec::with_capacity(target_count);
    let mut handles = Vec::with_capacity(target_count);

    for i in 0..target_count {
        let hits_c = hits.clone();
        let cur_c = in_flight.clone();
        let max_c = max_in_flight.clone();
        // Make target 0 slower than all later targets to verify deterministic log ordering.
        let delay_ms = if i == 0 { 160 } else { 70 };
        let app = Router::new().route(
            "/vfs/refresh",
            post(move || {
                let h = hits_c.clone();
                let cur = cur_c.clone();
                let mx = max_c.clone();
                async move {
                    let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                    mx.fetch_max(now, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    cur.fetch_sub(1, Ordering::SeqCst);
                    h.fetch_add(1, Ordering::SeqCst);
                    StatusCode::OK
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        handles.push(tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        }));
        targets.push(RcloneTarget {
            id: format!("rc-{}", i),
            name: format!("RC-{}", i),
            enabled: true,
            host: format!("http://{}", addr),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 15,
            wait_sync: true,
            regex_mappings: vec![],
            mappings: vec![],
        });
    }

    let hints = vec![RcloneRefreshHint {
        path: "/Movies/Demo (2026)/Demo.mkv".into(),
        is_dir: false,
        is_deleted: false,
    }];

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let logs = tokio::time::timeout(
        Duration::from_secs(10),
        dispatcher.notify_rclone(&[], &targets, &hints, true),
    )
    .await
    .expect("notify_rclone timed out");

    for h in handles {
        h.abort();
    }

    assert_eq!(hits.load(Ordering::SeqCst), target_count);
    assert_eq!(logs.len(), target_count);
    let peak = max_in_flight.load(Ordering::SeqCst);
    assert!(
        peak > 1,
        "expected concurrent target dispatch, peak={}",
        peak
    );
    assert!(
        peak <= IntegrationDispatcher::MAX_CONCURRENT_RCLONE_TARGETS,
        "peak concurrency {} exceeded cap {}",
        peak,
        IntegrationDispatcher::MAX_CONCURRENT_RCLONE_TARGETS
    );
    for (i, line) in logs.iter().enumerate() {
        assert!(
            line.contains(&format!("Rclone [RC-{}]", i)),
            "expected deterministic target order at idx {}, got: {}",
            i,
            line
        );
    }
}

#[tokio::test]
async fn test_notify_alist_concurrent_bounded_and_deterministic_order() {
    use axum::{http::StatusCode, routing::post, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    let target_count = IntegrationDispatcher::MAX_CONCURRENT_ALIST_TARGETS + 2;
    let hits = Arc::new(AtomicUsize::new(0));
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let mut targets = Vec::with_capacity(target_count);
    let mut handles = Vec::with_capacity(target_count);

    for i in 0..target_count {
        let hits_c = hits.clone();
        let cur_c = in_flight.clone();
        let max_c = max_in_flight.clone();
        let delay_ms = if i == 0 { 160 } else { 70 };
        let app = Router::new().route(
            "/api/fs/list",
            post(move || {
                let h = hits_c.clone();
                let cur = cur_c.clone();
                let mx = max_c.clone();
                async move {
                    let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                    mx.fetch_max(now, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    cur.fetch_sub(1, Ordering::SeqCst);
                    h.fetch_add(1, Ordering::SeqCst);
                    StatusCode::OK
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        handles.push(tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        }));
        targets.push(AlistTarget {
            id: format!("al-{}", i),
            name: format!("AL-{}", i),
            enabled: true,
            host: format!("http://{}", addr),
            token: "secret".into(),
            timeout_seconds: 15,
            regex_mappings: vec![],
            mappings: vec![],
        });
    }

    let paths = vec![("/Movies/Demo (2026)/Demo.mkv".to_string(), false)];

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let logs = tokio::time::timeout(
        Duration::from_secs(10),
        dispatcher.notify_alist(&targets, &paths),
    )
    .await
    .expect("notify_alist timed out");

    for h in handles {
        h.abort();
    }

    assert_eq!(hits.load(Ordering::SeqCst), target_count);
    assert_eq!(logs.len(), target_count);
    let peak = max_in_flight.load(Ordering::SeqCst);
    assert!(
        peak > 1,
        "expected concurrent alist dispatch, peak={}",
        peak
    );
    assert!(
        peak <= IntegrationDispatcher::MAX_CONCURRENT_ALIST_TARGETS,
        "peak concurrency {} exceeded cap {}",
        peak,
        IntegrationDispatcher::MAX_CONCURRENT_ALIST_TARGETS
    );
    for (i, line) in logs.iter().enumerate() {
        assert!(
            line.contains(&format!("Alist [AL-{}]", i)),
            "expected deterministic target order at idx {}, got: {}",
            i,
            line
        );
    }
}

#[tokio::test]
async fn test_full_refresh_rclone_targets_concurrent_bounded_and_ordered() {
    use axum::{http::StatusCode, routing::post, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    let target_count = IntegrationDispatcher::MAX_CONCURRENT_RCLONE_TARGETS + 2;
    let hits = Arc::new(AtomicUsize::new(0));
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let mut targets = Vec::with_capacity(target_count);
    let mut handles = Vec::with_capacity(target_count);

    for i in 0..target_count {
        let hits_c = hits.clone();
        let cur_c = in_flight.clone();
        let max_c = max_in_flight.clone();
        let delay_ms = if i == 0 { 160 } else { 70 };
        // Use a non-retryable 4xx failure so bounded-concurrency timing stays independent of 5xx retry backoff.
        let status = if i == 1 {
            StatusCode::FORBIDDEN
        } else {
            StatusCode::OK
        };
        let app = Router::new().route(
            "/vfs/refresh",
            post(move || {
                let h = hits_c.clone();
                let cur = cur_c.clone();
                let mx = max_c.clone();
                async move {
                    let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                    mx.fetch_max(now, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    cur.fetch_sub(1, Ordering::SeqCst);
                    h.fetch_add(1, Ordering::SeqCst);
                    status
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        handles.push(tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        }));
        targets.push(RcloneTarget {
            id: format!("rc-full-{}", i),
            name: format!("RC-Full-{}", i),
            enabled: true,
            host: format!("http://{}", addr),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 15,
            wait_sync: true,
            regex_mappings: vec![],
            mappings: vec![],
        });
    }

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let logs = tokio::time::timeout(
        Duration::from_secs(10),
        dispatcher.full_refresh_rclone_targets(&targets),
    )
    .await
    .expect("full_refresh_rclone_targets timed out");

    for h in handles {
        h.abort();
    }

    assert_eq!(hits.load(Ordering::SeqCst), target_count);
    assert_eq!(logs.len(), target_count);
    let peak = max_in_flight.load(Ordering::SeqCst);
    assert!(peak > 1, "expected concurrent full refresh, peak={}", peak);
    assert!(
        peak <= IntegrationDispatcher::MAX_CONCURRENT_RCLONE_TARGETS,
        "peak concurrency {} exceeded cap {}",
        peak,
        IntegrationDispatcher::MAX_CONCURRENT_RCLONE_TARGETS
    );
    for (i, line) in logs.iter().enumerate() {
        assert!(
            line.contains(&format!("Rclone [RC-Full-{}]", i)),
            "expected ordered result at idx {}, got: {}",
            i,
            line
        );
        if i == 1 {
            assert!(
                line.contains("失败"),
                "expected failure log for target 1: {}",
                line
            );
        } else {
            assert!(
                line.contains("已触发全盘强制刷新"),
                "expected success log: {}",
                line
            );
        }
    }
}

#[test]
fn test_compiled_path_mappings_equivalence_and_edge_cases() {
    use super::super::mapping::{compile_regex_rules, CompiledPathMappings};

    let shared = vec![
        RegexMappingRule {
            regex: "   ".into(),
            replacement: "/ignored".into(),
        },
        RegexMappingRule {
            regex: "[unclosed".into(),
            replacement: "/broken".into(),
        },
        RegexMappingRule {
            regex: " ^/drive1/(.*)$ ".into(),
            replacement: r"\stage1\$1".into(),
        },
        RegexMappingRule {
            regex: "^/keep/(.*)$".into(),
            replacement: "/keep/$1".into(),
        },
    ];
    let own = vec![
        RegexMappingRule {
            regex: "[still-invalid".into(),
            replacement: "/nope".into(),
        },
        RegexMappingRule {
            regex: "^/stage1/(.*)$".into(),
            replacement: r"\stage2\$1".into(),
        },
        RegexMappingRule {
            regex: "^/identity/(.*)$".into(),
            replacement: "/identity/$1".into(),
        },
    ];
    let prefixes = vec![
        PathRule {
            from_prefix: "   ".into(),
            to_prefix: "/blank".into(),
        },
        PathRule {
            from_prefix: r" \stage2 ".into(),
            to_prefix: r" \final\ ".into(),
        },
        PathRule {
            from_prefix: "/same".into(),
            to_prefix: "/same/".into(),
        },
        PathRule {
            from_prefix: "/same/sub".into(),
            to_prefix: "/shadowed".into(),
        },
    ];

    let compiled_shared = compile_regex_rules(&shared);
    let compiled = CompiledPathMappings::compile(&own, &prefixes);

    let cases = [
        (
            r"\drive1\Anime\Show\E01.mkv",
            "/final/Anime/Show/E01.mkv",
            true,
        ),
        ("/keep/Movie/A.mkv", "/keep/Movie/A.mkv", true),
        ("/identity/Docs/B.mkv", "/identity/Docs/B.mkv", true),
        // Identity prefix rule matches first, does not change string, and stops later prefix rules.
        ("/same/sub/File.mkv", "/same/sub/File.mkv", false),
        (r"\unmatched\Path\C.mkv", "/unmatched/Path/C.mkv", false),
    ];

    for (input, expected_path, expected_matched) in cases {
        let baseline =
            IntegrationDispatcher::apply_combined_mappings(input, &shared, &own, &prefixes);
        let actual = compiled.apply(input, &compiled_shared);
        assert_eq!(actual, baseline, "compiled mismatch for input: {}", input);
        assert_eq!(
            actual,
            (expected_path.to_string(), expected_matched),
            "unexpected result for input: {}",
            input
        );
    }
}

#[test]
fn test_prefix_mapping_trailing_slashes_sibling_boundaries_and_windows_roots() {
    use super::super::mapping::{reverse_map_emby_path, CompiledPathMappings};

    let trailing_rules = vec![PathRule {
        from_prefix: "/mnt/strm/".into(),
        to_prefix: "/media/strm/".into(),
    }];
    let compiled_trailing = CompiledPathMappings::compile(&[], &trailing_rules);

    assert_eq!(
        IntegrationDispatcher::apply_prefix_rules("/mnt/strm/Anime/ep1.strm", &trailing_rules),
        "/media/strm/Anime/ep1.strm"
    );
    assert_eq!(
        compiled_trailing.apply("/mnt/strm/Anime/ep1.strm", &[]),
        ("/media/strm/Anime/ep1.strm".to_string(), true)
    );
    // Sibling directory must not be rewritten.
    assert_eq!(
        IntegrationDispatcher::apply_prefix_rules("/mnt/strm2/Anime/ep1.strm", &trailing_rules),
        "/mnt/strm2/Anime/ep1.strm"
    );
    assert_eq!(
        compiled_trailing.apply("/mnt/strm2/Anime/ep1.strm", &[]),
        ("/mnt/strm2/Anime/ep1.strm".to_string(), false)
    );

    // Windows path and drive root preservation on all platforms.
    let win_rules = vec![
        PathRule {
            from_prefix: r"C:\strm\".into(),
            to_prefix: "/media/strm/".into(),
        },
        PathRule {
            from_prefix: r"D:\".into(),
            to_prefix: "/media/d/".into(),
        },
        PathRule {
            from_prefix: "/export/".into(),
            to_prefix: r"E:\".into(),
        },
    ];
    assert_eq!(
        IntegrationDispatcher::apply_prefix_rules(r"C:\strm\Anime\ep1.strm", &win_rules),
        "/media/strm/Anime/ep1.strm"
    );
    assert_eq!(
        IntegrationDispatcher::apply_prefix_rules(r"C:\strm2\Anime\ep1.strm", &win_rules),
        "C:/strm2/Anime/ep1.strm"
    );
    assert_eq!(
        IntegrationDispatcher::apply_prefix_rules(r"D:\Anime\ep1.strm", &win_rules),
        "/media/d/Anime/ep1.strm"
    );
    assert_eq!(
        IntegrationDispatcher::apply_prefix_rules("/export/Anime/ep1.strm", &win_rules),
        "E:/Anime/ep1.strm"
    );

    // POSIX root preservation.
    let root_rules = vec![PathRule {
        from_prefix: "/".into(),
        to_prefix: "/media/root/".into(),
    }];
    assert_eq!(
        IntegrationDispatcher::apply_prefix_rules("/Anime/ep1.strm", &root_rules),
        "/media/root/Anime/ep1.strm"
    );
    let to_root_rules = vec![PathRule {
        from_prefix: "/media/root/".into(),
        to_prefix: "/".into(),
    }];
    assert_eq!(
        IntegrationDispatcher::apply_prefix_rules("/media/root/Anime/ep1.strm", &to_root_rules),
        "/Anime/ep1.strm"
    );

    // Pure POSIX parent_dir_str behavior regardless of host OS.
    assert_eq!(
        super::super::mapping::parent_dir_str("Re:Zero/S01/ep1.mkv"),
        "Re:Zero/S01"
    );
    assert_eq!(super::super::mapping::parent_dir_str("Re:Zero"), "");
    assert_eq!(super::super::mapping::parent_dir_str("C:foo"), "");
    assert_eq!(
        super::super::mapping::parent_dir_str(r"\Media\Anime\ep1.strm"),
        "/Media/Anime"
    );
    assert_eq!(super::super::mapping::parent_dir_str("/"), "/");

    // Multi-server reverse mapping prioritizes query server_id, then payload metadata, then longest prefix across enabled servers.
    let mk_srv = |id: &str, name: &str, enabled: bool, rules: Vec<PathRule>| EmbyServerConfig {
        id: id.into(),
        name: name.into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled,
        host: "http://127.0.0.1:8096".into(),
        public_host: String::new(),
        api_key: String::new(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: rules,
    };
    let servers = vec![
        mk_srv(
            "srv-disabled",
            "DisabledEmby",
            false,
            vec![PathRule {
                from_prefix: "/disabled/strm/".into(),
                to_prefix: "/shared/anime/".into(),
            }],
        ),
        mk_srv(
            "srv-1",
            "PrimaryEmby",
            true,
            vec![PathRule {
                from_prefix: "/mnt/primary/".into(),
                to_prefix: "/shared/".into(),
            }],
        ),
        mk_srv(
            "srv-2",
            "SecondaryEmby",
            true,
            vec![PathRule {
                from_prefix: "/mnt/secondary/".into(),
                to_prefix: "/shared/anime/".into(),
            }],
        ),
    ];

    // Query server_id explicitly selects srv-1 even though srv-2 has a longer prefix.
    assert_eq!(
        reverse_map_emby_path(
            "/shared/anime/ep1.strm",
            &servers,
            Some("srv-1"),
            None,
            None
        ),
        "/mnt/primary/anime/ep1.strm"
    );
    // Payload server name selects srv-2.
    assert_eq!(
        reverse_map_emby_path(
            "/shared/anime/ep1.strm",
            &servers,
            None,
            None,
            Some("SecondaryEmby")
        ),
        "/mnt/secondary/ep1.strm"
    );
    // Fallback without server hints uses longest prefix across enabled servers (ignoring disabled server).
    assert_eq!(
        reverse_map_emby_path("/shared/anime/ep1.strm", &servers, None, None, None),
        "/mnt/secondary/ep1.strm"
    );
    // Sibling path is not rewritten in reverse either.
    assert_eq!(
        reverse_map_emby_path("/shared2/anime/ep1.strm", &servers, None, None, None),
        "/shared2/anime/ep1.strm"
    );
    // Unknown or disabled explicit server_id must not fall through to enabled servers' path_mappings.
    assert_eq!(
        reverse_map_emby_path(
            "/shared/anime/ep1.strm",
            &servers,
            Some("unknown-node"),
            None,
            None
        ),
        "/shared/anime/ep1.strm"
    );
    assert_eq!(
        reverse_map_emby_path(
            "/shared/anime/ep1.strm",
            &servers,
            Some("srv-disabled"),
            None,
            None
        ),
        "/shared/anime/ep1.strm"
    );
    // Explicit enabled server_id whose path_mappings do not match must not fall through to other servers.
    assert_eq!(
        reverse_map_emby_path(
            "/shared/movies/film.strm",
            &servers,
            Some("srv-2"),
            None,
            None
        ),
        "/shared/movies/film.strm"
    );
}

#[test]
fn test_resolve_emby_webhook_server_precedence_and_unknown_guard() {
    use super::super::mapping::{
        resolve_emby_aggregate_server_key, resolve_emby_enrichment_server, EmbyServerResolution,
        EmbyWebhookServerHints,
    };

    let make_srv = |id: &str, name: &str, enabled: bool, api_key: &str, rules: Vec<PathRule>| {
        EmbyServerConfig {
            id: id.into(),
            name: name.into(),
            server_type: crate::models::MediaServerType::Emby,
            enabled,
            host: format!("http://127.0.0.1/{}", id),
            public_host: format!("https://{}.example.com", id),
            api_key: api_key.into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: rules,
        }
    };

    let servers = vec![
        make_srv(
            "srv-no-creds",
            "NoCreds",
            true,
            "",
            vec![PathRule {
                from_prefix: "/mnt/nocreds/".into(),
                to_prefix: "/nocreds/".into(),
            }],
        ),
        make_srv(
            "srv-1",
            "PrimaryEmby",
            true,
            "key-1",
            vec![PathRule {
                from_prefix: "/mnt/primary/".into(),
                to_prefix: "/shared/".into(),
            }],
        ),
        make_srv(
            "srv-2",
            "SecondaryEmby",
            true,
            "key-2",
            vec![PathRule {
                from_prefix: "/mnt/secondary/".into(),
                to_prefix: "/shared/anime/".into(),
            }],
        ),
        make_srv("srv-disabled", "DisabledEmby", false, "key-3", vec![]),
    ];

    // Explicit query server_id wins over payload metadata and path_mappings.
    let res = resolve_emby_enrichment_server(
        &servers,
        EmbyWebhookServerHints {
            server_id_hint: Some("srv-1"),
            payload_server_id: Some("srv-2"),
            payload_server_name: Some("SecondaryEmby"),
            item_path: Some("/shared/anime/ep1.strm"),
        },
    );
    assert!(matches!(res, EmbyServerResolution::Matched(s) if s.id == "srv-1"));

    // Explicit unknown or disabled query server_id never falls back to another server.
    let unknown_res = resolve_emby_enrichment_server(
        &servers,
        EmbyWebhookServerHints {
            server_id_hint: Some("does-not-exist"),
            payload_server_name: Some("PrimaryEmby"),
            item_path: Some("/shared/anime/ep1.strm"),
            ..Default::default()
        },
    );
    assert!(matches!(
        unknown_res,
        EmbyServerResolution::ExplicitServerUnknown
    ));
    let disabled_res = resolve_emby_enrichment_server(
        &servers,
        EmbyWebhookServerHints {
            server_id_hint: Some("srv-disabled"),
            ..Default::default()
        },
    );
    assert!(matches!(
        disabled_res,
        EmbyServerResolution::ExplicitServerUnknown
    ));

    // Payload Server.Id takes precedence over Server.Name and path_mappings.
    let by_payload_id = resolve_emby_enrichment_server(
        &servers,
        EmbyWebhookServerHints {
            payload_server_id: Some("srv-1"),
            payload_server_name: Some("SecondaryEmby"),
            item_path: Some("/shared/anime/ep1.strm"),
            ..Default::default()
        },
    );
    assert!(matches!(by_payload_id, EmbyServerResolution::Matched(s) if s.id == "srv-1"));

    // Payload Server.Name matches when Server.Id is a remote Emby UUID not matching config IDs.
    let by_name = resolve_emby_enrichment_server(
        &servers,
        EmbyWebhookServerHints {
            payload_server_id: Some("remote-uuid"),
            payload_server_name: Some("SecondaryEmby"),
            item_path: Some("/shared/movie.strm"),
            ..Default::default()
        },
    );
    assert!(matches!(by_name, EmbyServerResolution::Matched(s) if s.id == "srv-2"));

    // Longest-prefix path_mappings selects srv-2 over srv-1 when no server metadata matches.
    let by_path = resolve_emby_enrichment_server(
        &servers,
        EmbyWebhookServerHints {
            item_path: Some("/shared/anime/ep1.strm"),
            ..Default::default()
        },
    );
    assert!(matches!(by_path, EmbyServerResolution::Matched(s) if s.id == "srv-2"));

    // When no hint matches, falls back to the first enabled server with credentials (skipping srv-no-creds).
    let fallback = resolve_emby_enrichment_server(&servers, EmbyWebhookServerHints::default());
    assert!(matches!(fallback, EmbyServerResolution::Matched(s) if s.id == "srv-1"));

    // Aggregate keys remain distinct across matched servers and unknown hints.
    let key1 = resolve_emby_aggregate_server_key(
        &servers,
        EmbyWebhookServerHints {
            server_id_hint: Some("srv-1"),
            ..Default::default()
        },
    );
    let key2 = resolve_emby_aggregate_server_key(
        &servers,
        EmbyWebhookServerHints {
            server_id_hint: Some("srv-2"),
            ..Default::default()
        },
    );
    let key_unknown = resolve_emby_aggregate_server_key(
        &servers,
        EmbyWebhookServerHints {
            server_id_hint: Some("missing"),
            ..Default::default()
        },
    );
    assert_eq!(key1, "srv:srv-1");
    assert_eq!(key2, "srv:srv-2");
    assert_eq!(key_unknown, "unknown:missing");
}

#[test]
fn test_rclone_and_alist_raw_rule_gating_with_invalid_or_blank_rules() {
    let invalid_shared = vec![
        RegexMappingRule {
            regex: "[invalid".into(),
            replacement: "/x".into(),
        },
        RegexMappingRule {
            regex: "   ".into(),
            replacement: "/y".into(),
        },
    ];
    let base_rc = RcloneTarget {
        id: "rc-gate".into(),
        name: "rc-gate".into(),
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
    let hints = vec![RcloneRefreshHint {
        path: "/Media/Anime/Show/E01.mkv".into(),
        is_dir: false,
        is_deleted: false,
    }];

    // Non-empty raw shared_regex with only invalid/blank rules must still skip unmatched paths.
    let skipped_shared =
        IntegrationDispatcher::plan_rclone_refreshes(&invalid_shared, &base_rc, &hints);
    assert!(skipped_shared.is_empty());

    // Non-empty raw target mappings with only blank from_prefix must still skip unmatched paths.
    let mut rc_blank_prefix = base_rc.clone();
    rc_blank_prefix.mappings = vec![PathRule {
        from_prefix: "   ".into(),
        to_prefix: "/dst".into(),
    }];
    assert!(IntegrationDispatcher::plan_rclone_refreshes(&[], &rc_blank_prefix, &hints).is_empty());

    // Identity regex match sets matched=true so the path is retained.
    let mut rc_identity = base_rc.clone();
    rc_identity.regex_mappings = vec![RegexMappingRule {
        regex: "^/Media/(.*)$".into(),
        replacement: "/Media/$1".into(),
    }];
    assert_eq!(
        IntegrationDispatcher::plan_rclone_refreshes(&[], &rc_identity, &hints),
        vec![("Media/Anime/Show".to_string(), false)]
    );

    // Alist skips unmatched paths when only invalid/blank raw rules are configured.
    let alist_invalid = AlistTarget {
        id: "al-invalid".into(),
        name: "al-invalid".into(),
        enabled: true,
        host: "http://127.0.0.1:5244".into(),
        token: String::new(),
        timeout_seconds: 30,
        regex_mappings: invalid_shared,
        mappings: vec![],
    };
    let cloud_paths = vec![("/Media/Anime/Show/E01.mkv".to_string(), false)];
    assert!(IntegrationDispatcher::plan_alist_refreshes(&alist_invalid, &cloud_paths).is_empty());

    // Alist handles regex-emitted backslash normalization before prefix matching.
    let alist_backslash = AlistTarget {
        id: "al-bs".into(),
        name: "al-bs".into(),
        enabled: true,
        host: "http://127.0.0.1:5244".into(),
        token: String::new(),
        timeout_seconds: 30,
        regex_mappings: vec![RegexMappingRule {
            regex: "^/Media/(.*)$".into(),
            replacement: r"\mapped\$1".into(),
        }],
        mappings: vec![PathRule {
            from_prefix: "/mapped".into(),
            to_prefix: "/alist/".into(),
        }],
    };
    assert_eq!(
        IntegrationDispatcher::plan_alist_refreshes(&alist_backslash, &cloud_paths),
        vec!["/alist/Anime/Show".to_string()]
    );
}

#[test]
fn test_batch_planning_precompiled_latency_and_equivalence() {
    use super::super::mapping::{compile_regex_rules, CompiledPathMappings};
    use std::time::Instant;

    let shared_regex = vec![
        RegexMappingRule {
            regex: "[bad-pattern".into(),
            replacement: "/ignored".into(),
        },
        RegexMappingRule {
            regex: "^/drive-a/library/([0-9]{4})/(.*)$".into(),
            replacement: "/lib/$1/$2".into(),
        },
        RegexMappingRule {
            regex: "^/drive-b/media/(.*)$".into(),
            replacement: "/media/$1".into(),
        },
    ];

    let rclone_targets: Vec<RcloneTarget> = (0..4)
        .map(|i| RcloneTarget {
            id: format!("rc-bench-{}", i),
            name: format!("RC-Bench-{}", i),
            enabled: true,
            host: "http://127.0.0.1:5572".into(),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 30,
            wait_sync: true,
            regex_mappings: vec![
                RegexMappingRule {
                    regex: format!("^/lib/2026/Target{}/(.*)$", i),
                    replacement: format!("/t{}/$1", i),
                },
                RegexMappingRule {
                    regex: "^/media/(Shows|Movies)/(.*)$".into(),
                    replacement: "/mnt/$1/$2".into(),
                },
            ],
            mappings: vec![PathRule {
                from_prefix: "/mnt".into(),
                to_prefix: "/vfs/".into(),
            }],
        })
        .collect();

    let alist_targets: Vec<AlistTarget> = (0..4)
        .map(|i| AlistTarget {
            id: format!("al-bench-{}", i),
            name: format!("AL-Bench-{}", i),
            enabled: true,
            host: "http://127.0.0.1:5244".into(),
            token: String::new(),
            timeout_seconds: 30,
            regex_mappings: vec![
                RegexMappingRule {
                    regex: "[invalid".into(),
                    replacement: "/skip".into(),
                },
                RegexMappingRule {
                    regex: format!("^/drive-a/library/2026/Target{}/(.*)$", i),
                    replacement: format!("/alist-{}/$1", i),
                },
                RegexMappingRule {
                    regex: "^/drive-b/media/(Shows|Movies)/(.*)$".into(),
                    replacement: "/alist-media/$1/$2".into(),
                },
            ],
            mappings: vec![PathRule {
                from_prefix: "/alist-media".into(),
                to_prefix: "/public/".into(),
            }],
        })
        .collect();

    let hints: Vec<RcloneRefreshHint> = (0..2000)
        .map(|i| {
            let path = match i % 3 {
                0 => format!(
                    "/drive-a/library/2026/Target{}/Show{}/E{:02}.mkv",
                    i % 4,
                    i % 15,
                    i
                ),
                1 => format!("/drive-b/media/Shows/Series{}/E{:02}.mkv", i % 15, i),
                _ => format!("/foreign/Other{}/E{:02}.mkv", i % 10, i),
            };
            RcloneRefreshHint {
                path,
                is_dir: false,
                is_deleted: false,
            }
        })
        .collect();

    let cloud_paths: Vec<(String, bool)> =
        hints.iter().map(|h| (h.path.clone(), h.is_dir)).collect();
    let baseline_sample_len = 150usize;

    // Uncompiled baseline on a representative prefix of the batch to keep debug test time bounded.
    let t_base = Instant::now();
    let mut baseline_rclone_matched = 0usize;
    for target in &rclone_targets {
        for h in &hints[..baseline_sample_len] {
            let (_, matched) = IntegrationDispatcher::apply_combined_mappings(
                &h.path,
                &shared_regex,
                &target.regex_mappings,
                &target.mappings,
            );
            if matched {
                baseline_rclone_matched += 1;
            }
        }
    }
    let mut baseline_alist_matched = 0usize;
    for target in &alist_targets {
        for (cp, _) in &cloud_paths[..baseline_sample_len] {
            let (_, matched) = IntegrationDispatcher::apply_combined_mappings(
                cp,
                &[],
                &target.regex_mappings,
                &target.mappings,
            );
            if matched {
                baseline_alist_matched += 1;
            }
        }
    }
    let baseline_elapsed = t_base.elapsed();

    // Compiled batch path across all 2,000 paths per target.
    let t_comp = Instant::now();
    let compiled_shared = compile_regex_rules(&shared_regex);
    let mut compiled_rclone_sample_matched = 0usize;
    for target in &rclone_targets {
        let compiled_target =
            CompiledPathMappings::compile(&target.regex_mappings, &target.mappings);
        for (idx, h) in hints.iter().enumerate() {
            let (_, matched) = compiled_target.apply(&h.path, &compiled_shared);
            if idx < baseline_sample_len && matched {
                compiled_rclone_sample_matched += 1;
            }
        }
        let plan = IntegrationDispatcher::plan_rclone_refreshes(&shared_regex, target, &hints);
        assert!(!plan.is_empty());
    }
    let mut compiled_alist_sample_matched = 0usize;
    for target in &alist_targets {
        let compiled_target =
            CompiledPathMappings::compile(&target.regex_mappings, &target.mappings);
        for (idx, (cp, _)) in cloud_paths.iter().enumerate() {
            let (_, matched) = compiled_target.apply(cp, &[]);
            if idx < baseline_sample_len && matched {
                compiled_alist_sample_matched += 1;
            }
        }
        let plan = IntegrationDispatcher::plan_alist_refreshes(target, &cloud_paths);
        assert!(!plan.is_empty());
    }
    let compiled_elapsed = t_comp.elapsed();

    assert_eq!(compiled_rclone_sample_matched, baseline_rclone_matched);
    assert_eq!(compiled_alist_sample_matched, baseline_alist_matched);
    let baseline_per_path_us = baseline_elapsed.as_secs_f64() * 1e6 / baseline_sample_len as f64;
    let compiled_per_path_us = compiled_elapsed.as_secs_f64() * 1e6 / hints.len() as f64;
    eprintln!(
        "[bench] rclone+alist 4x2 targets: baseline({} paths)={:?} ({:.1}us/path), compiled({} paths)={:?} ({:.1}us/path), speedup={:.2}x",
        baseline_sample_len,
        baseline_elapsed,
        baseline_per_path_us,
        hints.len(),
        compiled_elapsed,
        compiled_per_path_us,
        baseline_per_path_us / compiled_per_path_us.max(1e-9)
    );
    assert!(
        compiled_elapsed < baseline_elapsed,
        "expected precompiled batch planning for {} paths ({:?}) to beat per-path recompilation for {} paths ({:?})",
        hints.len(),
        compiled_elapsed,
        baseline_sample_len,
        baseline_elapsed
    );
}

#[test]
fn test_ancestor_pruning_deterministic_parity_against_bruteforce() {
    let protected = vec!["/Media/Shows".to_string(), "/Media/Movies".to_string()];

    // Mixed deep, sibling, root-adjacent, and backslash-normalized delete events.
    let raw_deletes = vec![
        ("/Media/Shows/Alpha", true),
        ("/Media/Shows/Alpha/Season 1", true),
        ("/Media/Shows/Alpha/Season 1/E01.strm", false),
        ("/Media/Shows/Alpha2/Season 1/E01.strm", false),
        ("/Media/Shows/Beta/", true),
        (r"\Media\Shows\Beta\S01\E01.strm", false),
        ("//Nas/Share/Show", true),
        ("//Nas/Share/Show/S01/E01.strm", false),
        ("//Nas/Share/Show2/S01/E01.strm", false),
        ("/Media/Movies/Solo.strm", false),
    ];
    let events: Vec<DownstreamChangeEvent> = raw_deletes
        .iter()
        .map(|&(p, is_dir)| DownstreamChangeEvent {
            action: "delete".into(),
            media_kind: if is_dir { "folder" } else { "strm" }.into(),
            is_dir,
            cloud_rel_path: p.into(),
            local_path: p.into(),
            file_size: if is_dir { 0 } else { 100 },
        })
        .collect();

    let actual_events = optimize_downstream_events(&events, &protected);
    let norm_dirs: Vec<String> = raw_deletes
        .iter()
        .filter(|&&(_, is_dir)| is_dir)
        .map(|&(p, _)| norm_slash_path(p))
        .collect();
    let expected_event_paths: Vec<String> = raw_deletes
        .iter()
        .map(|&(p, _)| norm_slash_path(p))
        .filter(|p| {
            !norm_dirs
                .iter()
                .any(|anc| is_strict_descendant_path(p, anc))
        })
        .collect();
    let actual_event_paths: Vec<String> = actual_events.into_iter().map(|e| e.local_path).collect();
    assert_eq!(actual_event_paths, expected_event_paths);

    // Parity check for optimize_deep_refresh_paths including root "/".
    let deep_inputs: HashSet<String> = [
        "/Media/Shows/Alpha",
        "/Media/Shows/Alpha/Season 1",
        "/Media/Shows/Alpha/Season 1/E01.strm",
        "/Media/Shows/Alpha2/Season 1/E01.strm",
        "//Nas/Share/Show",
        "//Nas/Share/Show/S01/E01.strm",
        "//Nas/Share/Show2/S01/E01.strm",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let actual_deep = optimize_deep_refresh_paths(&deep_inputs, &protected);
    let mut brute_candidates: Vec<String> =
        deep_inputs.iter().map(|p| norm_slash_path(p)).collect();
    brute_candidates.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
    brute_candidates.dedup();
    let mut expected_deep: Vec<String> = Vec::new();
    for cand in brute_candidates {
        if !expected_deep
            .iter()
            .any(|anc| is_strict_descendant_path(&cand, anc))
        {
            expected_deep.push(cand);
        }
    }
    assert_eq!(actual_deep, expected_deep);

    // Root "/" in deep refresh paths prunes all slash-rooted descendants.
    let root_inputs: HashSet<String> = ["/", "/Media/Shows/Alpha", "//Nas/Share/Show"]
        .into_iter()
        .map(String::from)
        .collect();
    assert_eq!(
        optimize_deep_refresh_paths(&root_inputs, &protected),
        vec!["/".to_string()]
    );

    // Parity check for plan_rclone_refreshes on mixed nested, sibling, and root-parent paths.
    let target = RcloneTarget {
        id: "rc-parity".into(),
        name: "RC-Parity".into(),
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
            path: "/Anime/Show".into(),
            is_dir: true,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: "/Anime/Show/Season 1".into(),
            is_dir: true,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: "/Anime/Show/Season 1/E01.mkv".into(),
            is_dir: false,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: "/Anime/Show2/Season 1/E01.mkv".into(),
            is_dir: false,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: "/RootFile.mkv".into(),
            is_dir: false,
            is_deleted: false,
        },
    ];
    let plan = IntegrationDispatcher::plan_rclone_refreshes(&[], &target, &hints);
    assert_eq!(
        plan,
        vec![
            ("".to_string(), false),
            ("Anime".to_string(), false),
            ("Anime/Show".to_string(), true),
            ("Anime/Show2/Season 1".to_string(), false),
        ]
    );
}

#[test]
fn test_ancestor_pruning_5000_paths_subsecond_scaling() {
    use std::time::{Duration, Instant};

    const DIR_ANCESTORS: usize = 1_000;
    const CHILD_PATHS: usize = 4_000;
    let protected = vec!["/Media/Shows".to_string(), "/Media/Movies".to_string()];

    let mut events = Vec::with_capacity(DIR_ANCESTORS + CHILD_PATHS);
    let mut deep_paths = HashSet::with_capacity(DIR_ANCESTORS + CHILD_PATHS);
    let mut rclone_hints = Vec::with_capacity(DIR_ANCESTORS + CHILD_PATHS);

    for i in 0..DIR_ANCESTORS {
        let lp = format!("/Media/Shows/Show{:04}", i);
        let cp = format!("/Shows/Show{:04}", i);
        events.push(DownstreamChangeEvent {
            action: "delete".into(),
            media_kind: "folder".into(),
            is_dir: true,
            cloud_rel_path: cp.clone(),
            local_path: lp.clone(),
            file_size: 0,
        });
        deep_paths.insert(lp);
        rclone_hints.push(RcloneRefreshHint {
            path: cp,
            is_dir: true,
            is_deleted: false,
        });
    }
    for i in 0..CHILD_PATHS {
        let (cp, lp) = if i % 2 == 0 {
            let d = i % DIR_ANCESTORS;
            (
                format!("/Shows/Show{:04}/Season 1/E{:04}.mkv", d, i),
                format!("/Media/Shows/Show{:04}/Season 1/E{:04}.strm", d, i),
            )
        } else {
            (
                format!("/Movies/Movie{:04}/Feature.mkv", i),
                format!("/Media/Movies/Movie{:04}/Feature.strm", i),
            )
        };
        events.push(DownstreamChangeEvent {
            action: "delete".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: cp.clone(),
            local_path: lp.clone(),
            file_size: 1024,
        });
        deep_paths.insert(lp);
        rclone_hints.push(RcloneRefreshHint {
            path: cp,
            is_dir: false,
            is_deleted: false,
        });
    }

    let target = RcloneTarget {
        id: "rc-scale".into(),
        name: "RC-Scale".into(),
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

    let t0 = Instant::now();
    let opt_events = optimize_downstream_events(&events, &protected);
    let opt_deep = optimize_deep_refresh_paths(&deep_paths, &protected);
    let planned_rclone = IntegrationDispatcher::plan_rclone_refreshes(&[], &target, &rclone_hints);
    let elapsed = t0.elapsed();

    assert_eq!(opt_events.len(), DIR_ANCESTORS + CHILD_PATHS / 2);
    assert!(!opt_deep.is_empty());
    assert!(!planned_rclone.is_empty());
    assert!(
        elapsed < Duration::from_secs(5),
        "5,000-path pruning across 1,000 ancestors must stay well under quadratic time (< 5s in debug), took {:?}",
        elapsed
    );
}

#[test]
fn test_plan_rclone_refreshes_preserves_whitespace_folder_segments() {
    let target = RcloneTarget {
        id: "rc-ws".into(),
        name: "RC-Whitespace".into(),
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

    // Trailing space on folder name must prune only its own subtree, not an unrelated trimmed sibling.
    let trailing_space_hints = vec![
        RcloneRefreshHint {
            path: "/Anime/Show ".into(),
            is_dir: true,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: "/Anime/Show/Season 1/E01.mkv".into(),
            is_dir: false,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: "/Anime/Show /Season 1/E01.mkv".into(),
            is_dir: false,
            is_deleted: false,
        },
    ];
    assert_eq!(
        IntegrationDispatcher::plan_rclone_refreshes(&[], &target, &trailing_space_hints),
        vec![
            ("Anime".to_string(), false),
            ("Anime/Show ".to_string(), true),
            ("Anime/Show/Season 1".to_string(), false),
        ]
    );

    // Whitespace-only child segment ("Anime/ ") must not collapse to "Anime" and drop siblings.
    let space_segment_hints = vec![
        RcloneRefreshHint {
            path: "/Anime/ ".into(),
            is_dir: true,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: "/Anime/Other/E01.mkv".into(),
            is_dir: false,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: "/Anime/ /Season 1/E01.mkv".into(),
            is_dir: false,
            is_deleted: false,
        },
    ];
    assert_eq!(
        IntegrationDispatcher::plan_rclone_refreshes(&[], &target, &space_segment_hints),
        vec![
            ("Anime".to_string(), false),
            ("Anime/ ".to_string(), true),
            ("Anime/Other".to_string(), false),
        ]
    );

    // Space-padded slash path (" / ") must not collapse to root "" and drop unrelated refreshes.
    let root_like_space_hints = vec![
        RcloneRefreshHint {
            path: " / ".into(),
            is_dir: true,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: " / /Child/E01.mkv".into(),
            is_dir: false,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: "/Anime/Show/E01.mkv".into(),
            is_dir: false,
            is_deleted: false,
        },
    ];
    assert_eq!(
        IntegrationDispatcher::plan_rclone_refreshes(&[], &target, &root_like_space_hints),
        vec![
            (" ".to_string(), false),
            (" / ".to_string(), true),
            ("Anime/Show".to_string(), false),
        ]
    );
}

#[tokio::test]
async fn test_rclone_and_alist_empty_disabled_and_partial_failure_fanout() {
    use axum::{http::StatusCode, routing::post, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let rclone_hits = Arc::new(AtomicUsize::new(0));
    let alist_ok_hits = Arc::new(AtomicUsize::new(0));
    let alist_fail_hits = Arc::new(AtomicUsize::new(0));

    let app = Router::new()
        .route(
            "/vfs/refresh",
            post({
                let h = Arc::clone(&rclone_hits);
                move || {
                    let h = Arc::clone(&h);
                    async move {
                        h.fetch_add(1, Ordering::SeqCst);
                        StatusCode::OK
                    }
                }
            }),
        )
        .route(
            "/ok/api/fs/list",
            post({
                let h = Arc::clone(&alist_ok_hits);
                move || {
                    let h = Arc::clone(&h);
                    async move {
                        h.fetch_add(1, Ordering::SeqCst);
                        StatusCode::OK
                    }
                }
            }),
        )
        .route(
            "/fail/api/fs/list",
            post({
                let h = Arc::clone(&alist_fail_hits);
                move || {
                    let h = Arc::clone(&h);
                    async move {
                        h.fetch_add(1, Ordering::SeqCst);
                        StatusCode::FORBIDDEN
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = super::AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let dispatcher = IntegrationDispatcher::new().unwrap();

    let active_rc = RcloneTarget {
        id: "rc-active".into(),
        name: "RC-Active".into(),
        enabled: true,
        host: format!("http://{}", addr),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 15,
        wait_sync: true,
        regex_mappings: vec![],
        mappings: vec![],
    };
    let disabled_rc = RcloneTarget {
        id: "rc-disabled".into(),
        name: "RC-Disabled".into(),
        enabled: false,
        ..active_rc.clone()
    };
    let hint = vec![RcloneRefreshHint {
        path: "/Movies/Demo/ep1.mkv".into(),
        is_dir: false,
        is_deleted: false,
    }];

    // Empty hints and disabled Rclone targets must produce no network traffic
    assert!(dispatcher
        .notify_rclone(&[], std::slice::from_ref(&active_rc), &[], true)
        .await
        .is_empty());
    assert!(dispatcher
        .notify_rclone(&[], &[disabled_rc], &hint, true)
        .await
        .is_empty());
    assert_eq!(rclone_hits.load(Ordering::SeqCst), 0);

    let ok_alist = AlistTarget {
        id: "al-ok".into(),
        name: "AL-OK".into(),
        enabled: true,
        host: format!("http://{}/ok", addr),
        token: "tok".into(),
        timeout_seconds: 15,
        regex_mappings: vec![],
        mappings: vec![],
    };
    let fail_alist = AlistTarget {
        id: "al-fail".into(),
        name: "AL-Fail".into(),
        enabled: true,
        host: format!("http://{}/fail", addr),
        token: "tok".into(),
        timeout_seconds: 15,
        regex_mappings: vec![],
        mappings: vec![],
    };
    let disabled_alist = AlistTarget {
        id: "al-disabled".into(),
        name: "AL-Disabled".into(),
        enabled: false,
        ..ok_alist.clone()
    };
    let paths = vec![("/Movies/Demo/ep1.mkv".to_string(), false)];

    // Empty paths and disabled Alist targets must produce no network traffic
    assert!(dispatcher
        .notify_alist(std::slice::from_ref(&ok_alist), &[])
        .await
        .is_empty());
    assert!(dispatcher
        .notify_alist(&[disabled_alist], &paths)
        .await
        .is_empty());
    assert_eq!(alist_ok_hits.load(Ordering::SeqCst), 0);

    // Partial failure fan-out isolates the failing Alist target and preserves target order
    let logs = dispatcher
        .notify_alist(&[fail_alist, ok_alist], &paths)
        .await;
    assert_eq!(logs.len(), 2);
    assert!(logs[0].contains("AL-Fail") && logs[0].contains("403"));
    assert!(logs[1].contains("AL-OK"));
    assert_eq!(alist_fail_hits.load(Ordering::SeqCst), 1);
    assert_eq!(alist_ok_hits.load(Ordering::SeqCst), 1);
}
