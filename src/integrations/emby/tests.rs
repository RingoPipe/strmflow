use super::super::IntegrationDispatcher;
use super::cover::try_read_local_cover_bytes;
use super::refresh::force_refresh_single_server;
use super::specs::extract_media_specs_from_emby_item;
use crate::models::EmbyServerConfig;
use std::sync::Arc;

#[test]
fn test_local_cover_prefers_backdrop_or_poster_and_checks_parent_series_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let series_dir = tmp.path().join("Anime").join("Frieren");
    let season_dir = series_dir.join("Season 01");
    std::fs::create_dir_all(&season_dir).unwrap();
    let strm = season_dir.join("ep01.strm");
    std::fs::write(&strm, "http://example/ep01").unwrap();
    std::fs::write(series_dir.join("fanart.jpg"), b"BACKDROP_BYTES").unwrap();
    std::fs::write(series_dir.join("poster.jpg"), b"POSTER_BYTES").unwrap();

    let roots = vec![tmp.path().to_string_lossy().to_string()];
    std::fs::write(season_dir.join("ep99-thumb.jpg"), b"OTHER_EP_THUMB").unwrap();

    let (bd, bd_ct) = try_read_local_cover_bytes(&strm.to_string_lossy(), &roots, true)
        .expect("should read parent fanart.jpg and ignore sibling ep99-thumb.jpg");
    assert_eq!(bd, b"BACKDROP_BYTES");
    assert_eq!(bd_ct, "image/jpeg");

    let (ps, ps_ct) = try_read_local_cover_bytes(&strm.to_string_lossy(), &roots, false)
        .expect("should read parent poster.jpg");
    assert_eq!(ps, b"POSTER_BYTES");
    assert_eq!(ps_ct, "image/jpeg");

    assert!(
        try_read_local_cover_bytes(&strm.to_string_lossy(), &[], true).is_none(),
        "must refuse unconfined reads when local_roots is empty"
    );

    let (mapped, _) = try_read_local_cover_bytes(
        "/emby_mount/Anime/Frieren/Season 01/ep01.strm",
        &roots,
        true,
    )
    .expect("should resolve via local_roots suffix");
    assert_eq!(mapped, b"BACKDROP_BYTES");
}

#[tokio::test]
async fn test_local_cover_respects_blocking_fs_semaphore_and_falls_back_to_remote_on_timeout() {
    use super::{enrich_emby_media_card_with_options, EmbyCoverFetchOptions};
    use crate::integrations::IntegrationDispatcher;
    use crate::models::EmbyServerConfig;
    use axum::{http::header, routing::get, Router};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let tmp = tempfile::tempdir().unwrap();
    let series_dir = tmp.path().join("Anime").join("Frieren");
    let season_dir = series_dir.join("Season 01");
    std::fs::create_dir_all(&season_dir).unwrap();
    let strm = season_dir.join("ep01.strm");
    std::fs::write(&strm, "http://example/ep01").unwrap();
    std::fs::write(series_dir.join("fanart.jpg"), b"LOCAL_BACKDROP").unwrap();

    let remote_hits = Arc::new(AtomicUsize::new(0));
    let remote_hits_srv = Arc::clone(&remote_hits);
    let app = Router::new().route(
        "/emby/Items/series-1/Images/Backdrop/0",
        get(move || {
            let hits = Arc::clone(&remote_hits_srv);
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                (
                    [(header::CONTENT_TYPE, "image/jpeg")],
                    b"REMOTE_BACKDROP".to_vec(),
                )
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let srv = EmbyServerConfig {
        id: "emby-local-guard".into(),
        name: "MockEmby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "secret".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    };
    let payload = json!({
        "Event": "library.new",
        "Item": {
            "Id": "ep-1",
            "SeriesId": "series-1",
            "Type": "Episode",
            "Name": "Ep 01",
            "SeriesName": "Frieren",
            "ParentIndexNumber": 1,
            "IndexNumber": 1,
            "Path": strm.to_string_lossy().to_string(),
            "Overview": "Already filled",
            "CommunityRating": 9.1,
            "ProviderIds": { "Tmdb": "12345", "Imdb": "tt12345" },
            "LibraryName": "Anime"
        }
    });

    let sem = Arc::new(tokio::sync::Semaphore::new(1));
    let held_permit = sem.clone().acquire_owned().await.unwrap();
    let roots = vec![tmp.path().to_string_lossy().to_string()];
    let opts_blocked = EmbyCoverFetchOptions {
        poster_style: "backdrop",
        tmdb_api_key: "",
        local_roots: &roots,
        moviepilot: None,
        blocking_fs_semaphore: Some(Arc::clone(&sem)),
        local_cover_timeout: Some(Duration::from_millis(80)),
    };

    let started = Instant::now();
    let card_fallback = enrich_emby_media_card_with_options(
        &dispatcher,
        std::slice::from_ref(&srv),
        &payload,
        None,
        Some(&dispatcher.lan_client),
        Some(&opts_blocked),
        None,
    )
    .await;
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "exhausted blocking_fs_semaphore must time out promptly instead of stalling"
    );
    assert_eq!(
        card_fallback.poster_bytes.as_deref(),
        Some(b"REMOTE_BACKDROP".as_slice()),
        "local cover timeout must degrade cleanly to remote Emby cover"
    );
    assert_eq!(remote_hits.load(Ordering::SeqCst), 1);

    drop(held_permit);
    let opts_open = EmbyCoverFetchOptions {
        poster_style: "backdrop",
        tmdb_api_key: "",
        local_roots: &roots,
        moviepilot: None,
        blocking_fs_semaphore: Some(Arc::clone(&sem)),
        local_cover_timeout: Some(Duration::from_secs(1)),
    };
    let card_local = enrich_emby_media_card_with_options(
        &dispatcher,
        &[srv],
        &payload,
        None,
        Some(&dispatcher.lan_client),
        Some(&opts_open),
        None,
    )
    .await;
    assert_eq!(
        card_local.poster_bytes.as_deref(),
        Some(b"LOCAL_BACKDROP".as_slice()),
        "available permit should read local cover directly"
    );
    assert_eq!(remote_hits.load(Ordering::SeqCst), 1);

    server.abort();
}

#[tokio::test]
async fn test_resolve_emby_library_name_caches_and_coalesces_concurrent_requests() {
    use super::{resolve_emby_library_name, EmbyClient};
    use crate::integrations::IntegrationDispatcher;
    use crate::models::EmbyServerConfig;
    use axum::{routing::get, Json, Router};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);
    let app = Router::new().route(
        "/emby/Library/SelectableMediaFolders",
        get(move || {
            let hits = Arc::clone(&hits_srv);
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(60)).await;
                Json(json!([
                    {
                        "Name": "AnimeLib",
                        "SubFolders": [
                            { "Path": "/media/anime" }
                        ]
                    }
                ]))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let srv = EmbyServerConfig {
        id: "emby-cache-1".into(),
        name: "MockEmby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "secret".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    };

    let mut joins = Vec::new();
    for ep in 1..=6u32 {
        let disp = dispatcher.clone();
        let srv_c = srv.clone();
        joins.push(tokio::spawn(async move {
            let client = EmbyClient::from_server(&disp, &srv_c);
            resolve_emby_library_name(&client, &format!("/media/anime/Show/S01E{:02}.strm", ep))
                .await
        }));
    }
    for j in joins {
        assert_eq!(j.await.unwrap(), "AnimeLib");
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "concurrent library folder lookups should coalesce into a single Emby request"
    );

    let client = EmbyClient::from_server(&dispatcher, &srv);
    assert_eq!(
        resolve_emby_library_name(&client, "/media/anime/Other/S01E01.strm").await,
        "AnimeLib"
    );
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "subsequent lookup within TTL should hit cache"
    );

    dispatcher.update_outbound_policy(false, &[]);
    assert_eq!(
        resolve_emby_library_name(&client, "/media/anime/Other/S01E02.strm").await,
        "AnimeLib"
    );
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "update_outbound_policy must invalidate Emby library folders cache"
    );

    server.abort();
}

#[tokio::test]
async fn test_proxy_emby_image_variant_coalesces_concurrent_requests() {
    use super::super::emby_dashboard::proxy_emby_image_variant;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::EmbyServerConfig;
    use axum::{http::header, routing::get, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);
    let app = Router::new().route(
        "/emby/Items/series-9/Images/Backdrop/0",
        get(move || {
            let hits = Arc::clone(&hits_srv);
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(60)).await;
                (
                    [(header::CONTENT_TYPE, "image/jpeg")],
                    b"IMG_BYTES".to_vec(),
                )
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let srv = EmbyServerConfig {
        id: "emby-img-1".into(),
        name: "MockEmby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "secret".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    };

    let mut joins = Vec::new();
    for _ in 0..5 {
        let disp = dispatcher.clone();
        let srv_c = srv.clone();
        joins.push(tokio::spawn(async move {
            proxy_emby_image_variant(&disp, &srv_c, "series-9", "Backdrop/0", 1280, 88)
                .await
                .unwrap()
        }));
    }
    for j in joins {
        let (bytes, ctype) = j.await.unwrap();
        assert_eq!(bytes, b"IMG_BYTES");
        assert_eq!(ctype, "image/jpeg");
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "concurrent identical remote cover fetches must coalesce via singleflight lock"
    );

    server.abort();
}

#[tokio::test]
async fn test_grouped_series_webhook_drills_down_with_homogeneous_and_mixed_consensus() {
    use super::{enrich_emby_media_card_with_options, EmbyCoverFetchOptions};
    use axum::{extract::Query, routing::get, Json, Router};
    use std::collections::HashMap;
    use std::sync::Arc;
    use tokio::sync::Mutex;

    let mock_episodes: Arc<Mutex<Vec<serde_json::Value>>> = Arc::new(Mutex::new(Vec::new()));
    let mock_episodes_route = mock_episodes.clone();
    let app = Router::new()
        .route(
            "/emby/Items",
            get(move |Query(params): Query<HashMap<String, String>>| {
                let episodes_store = mock_episodes_route.clone();
                async move {
                    if params.get("IncludeItemTypes").map(String::as_str) == Some("Episode") {
                        let items = episodes_store.lock().await.clone();
                        return Json(serde_json::json!({ "Items": items }));
                    }
                    if params.get("Ids").map(String::as_str) == Some("series-100") {
                        return Json(serde_json::json!({
                            "Items": [{
                                "Id": "series-100",
                                "Type": "Series",
                                "Name": "冰剑的魔术师将要统一世界",
                                "Path": "/mnt2/strm/pilipili/新番连载/冰剑的魔术师将要统一世界 (2023)",
                                "CommunityRating": 4.7,
                                "ProviderIds": { "Tmdb": "200777" }
                            }]
                        }));
                    }
                    if params.get("Ids").map(String::as_str) == Some("series-200,ep-mv-1") {
                        return Json(serde_json::json!({
                            "Items": [
                                {
                                    "Id": "series-200",
                                    "Type": "Series",
                                    "Name": "Fate strange Fake",
                                    "Path": "/mnt2/strm/Anime/Fate strange Fake (2024)"
                                },
                                {
                                    "Id": "ep-mv-1",
                                    "Type": "Episode",
                                    "SeriesId": "series-200",
                                    "Path": "/mnt2/strm/Anime/Fate strange Fake (2024)/Season 1/Fate strange Fake S01E01 1080p.简繁内封.绿茶字幕组.strm",
                                    "MediaSources": [
                                        {
                                            "Path": "/mnt2/strm/Anime/Fate strange Fake (2024)/Season 1/Fate strange Fake S01E01 1080p.简繁内封.绿茶字幕组.strm",
                                            "MediaStreams": [
                                                { "Type": "Video", "Width": 1920, "Height": 1080, "Codec": "hevc" }
                                            ]
                                        },
                                        {
                                            "Path": "/mnt2/strm/Anime/Fate strange Fake (2024)/Season 1/Fate strange Fake S01E01 1080p.x265.ADE.strm",
                                            "MediaStreams": [
                                                { "Type": "Video", "Width": 1920, "Height": 1080, "Codec": "hevc" }
                                            ]
                                        }
                                    ]
                                }
                            ]
                        }));
                    }
                    Json(serde_json::json!({ "Items": [] }))
                }
            }),
        )
        .route(
            "/emby/Shows/series-fallback/Episodes",
            get(|| async {
                Json(serde_json::json!({
                    "Items": [{
                        "Id": "ep-fb-11",
                        "Type": "Episode",
                        "ParentIndexNumber": 1,
                        "IndexNumber": 11,
                        "Path": "/mnt2/strm/pilipili/新番连载/被流放/Season 1/被流放的开挂魔术师讴歌随心所欲第二人生 S01E11 1080p.简繁特效.Crunchyroll@Nest.strm"
                    }]
                }))
            }),
        )
        .route(
            "/emby/Library/SelectableMediaFolders",
            get(|| async {
                Json(serde_json::json!([
                    { "Name": "新番连载", "SubFolders": [{ "Path": "/mnt2/strm/pilipili/新番连载" }] }
                ]))
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let srv = EmbyServerConfig {
        id: "emby-group-1".into(),
        name: "MockEmby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "secret".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    };
    let opts = EmbyCoverFetchOptions {
        poster_style: "none",
        tmdb_api_key: "",
        local_roots: &[],
        moviepilot: None,
        blocking_fs_semaphore: None,
        local_cover_timeout: None,
    };

    // Case 1: Single-episode grouped Series webhook (S02 E11) drills down to episode .strm
    *mock_episodes.lock().await = vec![
        serde_json::json!({
            "Id": "ep-11",
            "Type": "Episode",
            "ParentIndexNumber": 2,
            "IndexNumber": 11,
            "Path": "/mnt2/strm/pilipili/新番连载/冰剑的魔术师将要统一世界 (2023)/Season 2/冰剑的魔术师将要统一世界 S02E11 1080p.WEB-DL.简繁内封.LoliHouse.strm"
        }),
        serde_json::json!({
            "Id": "ep-10",
            "Type": "Episode",
            "ParentIndexNumber": 2,
            "IndexNumber": 10,
            "Path": "/mnt2/strm/pilipili/新番连载/冰剑的魔术师将要统一世界 (2023)/Season 2/冰剑的魔术师将要统一世界 S02E10 2160p.BDRip.NC-Raws.strm"
        }),
    ];
    let payload_s02e11 = serde_json::json!({
        "Event": "library.new",
        "Title": "冰剑的魔术师将要统一世界: S02E11 已添加",
        "Description": "S02E11 - 第11集",
        "Item": {
            "Id": "series-100",
            "Type": "Series",
            "Name": "冰剑的魔术师将要统一世界",
            "Path": "/mnt2/strm/pilipili/新番连载/冰剑的魔术师将要统一世界 (2023)"
        }
    });
    let card1 = enrich_emby_media_card_with_options(
        &dispatcher,
        std::slice::from_ref(&srv),
        &payload_s02e11,
        None,
        None,
        Some(&opts),
        None,
    )
    .await;
    assert_eq!(card1.episode_label, "S02 E11");
    assert_eq!(card1.resolution, "1080p");
    assert_eq!(card1.media_source, "WEB-DL");
    assert_eq!(card1.release_group, "LoliHouse");

    // Case 2: Multi-episode grouped Series webhook (S02 E01-E02), homogeneous -> show both
    *mock_episodes.lock().await = vec![
        serde_json::json!({
            "Id": "ep-1",
            "Type": "Episode",
            "ParentIndexNumber": 2,
            "IndexNumber": 1,
            "Path": "/mnt2/strm/pilipili/新番连载/冰剑/Season 2/冰剑 S02E01 1080p.WEB-DL.LoliHouse.strm"
        }),
        serde_json::json!({
            "Id": "ep-2",
            "Type": "Episode",
            "ParentIndexNumber": 2,
            "IndexNumber": 2,
            "Path": "/mnt2/strm/pilipili/新番连载/冰剑/Season 2/冰剑 S02E02 1080p.WEB-DL.LoliHouse.strm"
        }),
    ];
    let payload_s02e01_02 = serde_json::json!({
        "Event": "library.new",
        "Description": "S02E01 - Ep1\nS02E02 - Ep2",
        "Item": {
            "Id": "series-100",
            "Type": "Series",
            "Name": "冰剑的魔术师将要统一世界",
            "Path": "/mnt2/strm/pilipili/新番连载/冰剑"
        }
    });
    let card2 = enrich_emby_media_card_with_options(
        &dispatcher,
        std::slice::from_ref(&srv),
        &payload_s02e01_02,
        None,
        None,
        Some(&opts),
        None,
    )
    .await;
    assert_eq!(card2.resolution, "1080p");
    assert_eq!(card2.media_source, "WEB-DL");
    assert_eq!(card2.release_group, "LoliHouse");

    // Case 3: Multi-episode grouped Series webhook, same resolution but different release groups
    *mock_episodes.lock().await = vec![
        serde_json::json!({
            "Id": "ep-1",
            "Type": "Episode",
            "ParentIndexNumber": 2,
            "IndexNumber": 1,
            "Path": "/mnt2/strm/pilipili/新番连载/冰剑/Season 2/冰剑 S02E01 1080p.WEB-DL.LoliHouse.strm"
        }),
        serde_json::json!({
            "Id": "ep-2",
            "Type": "Episode",
            "ParentIndexNumber": 2,
            "IndexNumber": 2,
            "Path": "/mnt2/strm/pilipili/新番连载/冰剑/Season 2/冰剑 S02E02 1080p.WEB-DL.NC-Raws.strm"
        }),
    ];
    let card3 = enrich_emby_media_card_with_options(
        &dispatcher,
        std::slice::from_ref(&srv),
        &payload_s02e01_02,
        None,
        None,
        Some(&opts),
        None,
    )
    .await;
    assert_eq!(card3.resolution, "1080p");
    assert_eq!(card3.media_source, "WEB-DL");
    assert_eq!(
        card3.release_group, "",
        "mixed release groups must not be force-displayed"
    );

    // Case 4: Multi-episode grouped Series webhook, different resolutions & groups -> clear both
    *mock_episodes.lock().await = vec![
        serde_json::json!({
            "Id": "ep-1",
            "Type": "Episode",
            "ParentIndexNumber": 2,
            "IndexNumber": 1,
            "Path": "/mnt2/strm/pilipili/新番连载/冰剑/Season 2/冰剑 S02E01 1080p.WEB-DL.HEVC.LoliHouse.strm"
        }),
        serde_json::json!({
            "Id": "ep-2",
            "Type": "Episode",
            "ParentIndexNumber": 2,
            "IndexNumber": 2,
            "Path": "/mnt2/strm/pilipili/新番连载/冰剑/Season 2/冰剑 S02E02 2160p.WEB-DL.HEVC.NC-Raws.strm"
        }),
    ];
    let card4 = enrich_emby_media_card_with_options(
        &dispatcher,
        std::slice::from_ref(&srv),
        &payload_s02e01_02,
        None,
        None,
        Some(&opts),
        None,
    )
    .await;
    assert_eq!(card4.resolution, "");
    assert_eq!(card4.media_source, "");
    assert_eq!(card4.video_codec, "");
    assert_eq!(card4.release_group, "");

    // Case 5: Single Episode with multi-version MediaSources (same 1080p HEVC, different groups)
    let payload_mv = serde_json::json!({
        "Event": "library.new",
        "Item": {
            "Id": "ep-mv-1",
            "SeriesId": "series-200",
            "Type": "Episode",
            "SeriesName": "Fate strange Fake",
            "ParentIndexNumber": 1,
            "IndexNumber": 1
        }
    });
    let card5 = enrich_emby_media_card_with_options(
        &dispatcher,
        std::slice::from_ref(&srv),
        &payload_mv,
        None,
        None,
        Some(&opts),
        None,
    )
    .await;
    assert_eq!(card5.resolution, "1080p");
    assert_eq!(card5.video_codec, "HEVC");
    assert_eq!(
        card5.release_group, "",
        "multi-version episode with different groups must hide release_group"
    );
    assert!(
        card5.suppress_path_spec_fallback,
        "multi-version conflict must set suppress_path_spec_fallback so renderer will not resurrect item_path group"
    );

    // Case 6: /emby/Items?ParentId returns empty -> falls back to /emby/Shows/{id}/Episodes
    *mock_episodes.lock().await = Vec::new();
    let payload_fallback = serde_json::json!({
        "Event": "library.new",
        "Description": "S01E11 - 第11集",
        "Item": {
            "Id": "series-fallback",
            "Type": "Series",
            "Name": "被流放的开挂魔术师讴歌随心所欲第二人生",
            "Path": "/mnt2/strm/pilipili/新番连载/被流放"
        }
    });
    let card6 = enrich_emby_media_card_with_options(
        &dispatcher,
        std::slice::from_ref(&srv),
        &payload_fallback,
        None,
        None,
        Some(&opts),
        None,
    )
    .await;
    assert_eq!(card6.episode_label, "S01 E11");
    assert_eq!(card6.resolution, "1080p");
    assert_eq!(card6.language, "简繁特效");
    assert_eq!(card6.release_group, "Crunchyroll@Nest");
    assert!(!card6.suppress_path_spec_fallback);

    server.abort();
}

#[tokio::test]
async fn test_emby_season_non_contiguous_drilldown_and_hardening() {
    use super::*;
    use axum::{
        extract::{Query, State},
        http::Uri,
        routing::get,
        Json, Router,
    };
    use std::collections::HashMap;
    use std::sync::Arc;
    use tokio::sync::Mutex;

    type MockDrilldownState = (Arc<Mutex<Vec<serde_json::Value>>>, Arc<Mutex<Vec<String>>>);

    let mock_episodes: Arc<Mutex<Vec<serde_json::Value>>> = Arc::new(Mutex::new(Vec::new()));
    let shows_uris: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let app = Router::new()
        .route(
            "/emby/Items",
            get(
                |State((eps, _)): State<MockDrilldownState>,
                 Query(q): Query<HashMap<String, String>>| async move {
                    if q.contains_key("ParentId") {
                        let list = eps.lock().await.clone();
                        return Json(serde_json::json!({ "Items": list }));
                    }
                    Json(serde_json::json!({ "Items": [] }))
                },
            ),
        )
        .route(
            "/emby/Shows/:series_id/Episodes",
            get(
                |State((_, uris)): State<MockDrilldownState>, uri: Uri| async move {
                    uris.lock().await.push(uri.path().to_string());
                    Json(serde_json::json!({
                        "Items": [{
                            "Id": "ep-enc-1",
                            "Type": "Episode",
                            "ParentIndexNumber": 1,
                            "IndexNumber": 1,
                            "Path": "/mnt/anime/Show/Season 1/Show S01E01 1080p.WEB-DL.LoliHouse.strm"
                        }]
                    }))
                },
            ),
        )
        .with_state((Arc::clone(&mock_episodes), Arc::clone(&shows_uris)));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let srv = EmbyServerConfig {
        id: "emby-season-hardening".into(),
        name: "MockEmby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "secret".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    };
    let opts = EmbyCoverFetchOptions {
        poster_style: "none",
        tmdb_api_key: "",
        local_roots: &[],
        moviepilot: None,
        blocking_fs_semaphore: None,
        local_cover_timeout: None,
    };

    // Grouped Season webhook with non-contiguous S01E01 and S01E05 must record [1, 5],
    // format `S01 E01, E05`, and ignore E03's conflicting specs during drill-down.
    *mock_episodes.lock().await = vec![
        serde_json::json!({
            "Id": "ep-1",
            "Type": "Episode",
            "ParentIndexNumber": 1,
            "IndexNumber": 1,
            "Path": "/mnt/anime/Show/Season 1/Show S01E01 1080p.WEB-DL.LoliHouse.strm"
        }),
        serde_json::json!({
            "Id": "ep-3",
            "Type": "Episode",
            "ParentIndexNumber": 1,
            "IndexNumber": 3,
            "Path": "/mnt/anime/Show/Season 1/Show S01E03 2160p.BDRip.NC-Raws.strm"
        }),
        serde_json::json!({
            "Id": "ep-5",
            "Type": "Episode",
            "ParentIndexNumber": 1,
            "IndexNumber": 5,
            "Path": "/mnt/anime/Show/Season 1/Show S01E05 1080p.WEB-DL.LoliHouse.strm"
        }),
    ];
    let season_payload = serde_json::json!({
        "Event": "library.new",
        "Description": "S01E01 - First\nS01E05 - Fifth",
        "Item": {
            "Id": "season-100",
            "SeriesId": "series-100",
            "Type": "Season",
            "SeriesName": "葬送的芙莉莲",
            "IndexNumber": 1,
            "Path": "/mnt/anime/Show 4K/Season 1"
        }
    });
    let season_card = enrich_emby_media_card_with_options(
        &dispatcher,
        std::slice::from_ref(&srv),
        &season_payload,
        None,
        None,
        Some(&opts),
        None,
    )
    .await;
    assert_eq!(season_card.episode_numbers, vec![1, 5]);
    assert_eq!(season_card.episode_label, "S01 E01, E05");
    assert_eq!(season_card.resolution, "1080p");
    assert_eq!(season_card.media_source, "WEB-DL");
    assert_eq!(season_card.release_group, "LoliHouse");

    // Series container whose folder name includes a resolution token still drills down.
    let series_with_res_folder = serde_json::json!({
        "Event": "library.new",
        "Description": "S01E01 - First",
        "Item": {
            "Id": "series-res-folder",
            "Type": "Series",
            "Name": "Show",
            "Path": "/mnt/anime/Show 4K"
        }
    });
    let folder_card = enrich_emby_media_card_with_options(
        &dispatcher,
        std::slice::from_ref(&srv),
        &series_with_res_folder,
        None,
        None,
        Some(&opts),
        None,
    )
    .await;
    assert_eq!(folder_card.resolution, "1080p");
    assert_eq!(folder_card.release_group, "LoliHouse");

    // Season without SeriesId must NOT fall back to `/emby/Shows/{season_id}/Episodes`.
    *mock_episodes.lock().await = Vec::new();
    shows_uris.lock().await.clear();
    let season_no_series_id = serde_json::json!({
        "Event": "library.new",
        "Description": "S01E01 - First",
        "Item": {
            "Id": "season-only-id",
            "Type": "Season",
            "Name": "Season 1",
            "IndexNumber": 1,
            "Path": "/mnt/anime/Show/Season 1"
        }
    });
    let _ = enrich_emby_media_card_with_options(
        &dispatcher,
        std::slice::from_ref(&srv),
        &season_no_series_id,
        None,
        None,
        Some(&opts),
        None,
    )
    .await;
    assert!(
        shows_uris.lock().await.is_empty(),
        "Season item_id must never be sent to /emby/Shows/{{id}}/Episodes"
    );

    // Series fallback to `/emby/Shows/{id}/Episodes` must reject invalid series_lookup_id
    // without issuing outbound requests, while still allowing valid trimmed IDs.
    let series_invalid_id = serde_json::json!({
        "Event": "library.new",
        "Description": "S01E01 - First",
        "Item": {
            "Id": "series/a b#1",
            "Type": "Series",
            "Name": "Show",
            "Path": "/mnt/anime/Show"
        }
    });
    let rejected_card = enrich_emby_media_card_with_options(
        &dispatcher,
        std::slice::from_ref(&srv),
        &series_invalid_id,
        None,
        None,
        Some(&opts),
        None,
    )
    .await;
    assert!(
        shows_uris.lock().await.is_empty(),
        "Invalid series_lookup_id must not trigger /emby/Shows/{{id}}/Episodes"
    );
    assert!(rejected_card.resolution.is_empty());

    let series_valid_id = serde_json::json!({
        "Event": "library.new",
        "Description": "S01E01 - First",
        "Item": {
            "Id": " 550e8400-e29b-41d4-a716-446655440000 ",
            "Type": "Series",
            "Name": "Show",
            "Path": "/mnt/anime/Show"
        }
    });
    let valid_card = enrich_emby_media_card_with_options(
        &dispatcher,
        std::slice::from_ref(&srv),
        &series_valid_id,
        None,
        None,
        Some(&opts),
        None,
    )
    .await;
    let recorded_uris = shows_uris.lock().await.clone();
    assert_eq!(
        recorded_uris,
        vec!["/emby/Shows/550e8400-e29b-41d4-a716-446655440000/Episodes".to_string()]
    );
    assert_eq!(valid_card.resolution, "1080p");
    assert_eq!(valid_card.release_group, "LoliHouse");

    server.abort();
}

#[test]
fn is_valid_emby_item_id_enforces_allowlist() {
    use super::library::is_valid_emby_item_id;

    assert!(is_valid_emby_item_id("12345"));
    assert!(is_valid_emby_item_id(
        "550e8400-e29b-41d4-a716-446655440000"
    ));
    assert!(is_valid_emby_item_id("deadbeef0123456789abcdef"));
    assert!(is_valid_emby_item_id("series_01-alpha"));
    assert!(is_valid_emby_item_id(" 12345 "));
    assert!(is_valid_emby_item_id(&"a".repeat(128)));

    for invalid in [
        "",
        "   ",
        "..",
        "../System/Info",
        "series/../other",
        "series/1",
        "series\\1",
        "123?api_key=leak",
        "123#frag",
        "series 1",
        "series\t1",
        "series\n1",
        "剧集1",
    ] {
        assert!(
            !is_valid_emby_item_id(invalid),
            "expected invalid Emby item ID to be rejected: {:?}",
            invalid
        );
    }
    assert!(!is_valid_emby_item_id(&"a".repeat(129)));
}

#[tokio::test]
async fn enrich_emby_media_card_rejects_malformed_series_ids_without_outbound_requests() {
    use super::*;
    use axum::extract::State;
    use axum::http::Uri;
    use axum::routing::get;
    use axum::{Json, Router};
    use tokio::sync::Mutex;

    let unexpected_paths: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let app = Router::new()
        .route(
            "/emby/Items",
            get(|| async { Json(serde_json::json!({ "Items": [] })) }),
        )
        .fallback(
            |State(paths): State<Arc<Mutex<Vec<String>>>>, uri: Uri| async move {
                paths.lock().await.push(uri.to_string());
                Json(serde_json::json!({ "Items": [] }))
            },
        )
        .with_state(Arc::clone(&unexpected_paths));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let srv = EmbyServerConfig {
        id: "emby-validate-series-id".into(),
        name: "MockEmby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "secret".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    };
    let opts = EmbyCoverFetchOptions {
        poster_style: "none",
        tmdb_api_key: "",
        local_roots: &[],
        moviepilot: None,
        blocking_fs_semaphore: None,
        local_cover_timeout: None,
    };

    let overlong = "a".repeat(129);
    let malformed_ids = [
        "..",
        "../System/Info",
        "series/1",
        "series\\1",
        "series?foo=1",
        "series#frag",
        "series 1",
        overlong.as_str(),
    ];

    for bad_id in malformed_ids {
        let payload = serde_json::json!({
            "Event": "library.new",
            "Description": "S01E01 - First",
            "Item": {
                "Id": bad_id,
                "SeriesId": bad_id,
                "Type": "Series",
                "Name": "Show"
            }
        });
        let _ = enrich_emby_media_card_with_options(
            &dispatcher,
            std::slice::from_ref(&srv),
            &payload,
            None,
            None,
            Some(&opts),
            None,
        )
        .await;
    }

    assert!(
        unexpected_paths.lock().await.is_empty(),
        "Malformed series/item IDs must not trigger outbound path-interpolated requests, got: {:?}",
        *unexpected_paths.lock().await
    );

    server.abort();
}

#[tokio::test]
async fn force_refresh_single_server_skips_invalid_item_ids() {
    use super::*;
    use axum::extract::State;
    use axum::http::{StatusCode, Uri};
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use tokio::sync::Mutex;

    let refresh_paths: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let overlong = "x".repeat(129);
    let items_payload = serde_json::json!({
        "Items": [
            { "Id": " 12345 " },
            { "Id": ".." },
            { "Id": "../System/Info" },
            { "Id": "bad/id" },
            { "Id": "bad\\id" },
            { "Id": "bad?q=1" },
            { "Id": "bad#frag" },
            { "Id": "bad id" },
            { "Id": overlong },
            { "Id": "a1b2c3d4-5678-90ab-cdef-1234567890ab" }
        ]
    });

    let app = Router::new()
        .route(
            "/emby/Items",
            get({
                let payload = items_payload.clone();
                move || {
                    let payload = payload.clone();
                    async move { Json(payload) }
                }
            }),
        )
        .fallback(post(
            |State(paths): State<Arc<Mutex<Vec<String>>>>, uri: Uri| async move {
                paths.lock().await.push(uri.path().to_string());
                StatusCode::NO_CONTENT
            },
        ))
        .with_state(Arc::clone(&refresh_paths));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let srv = EmbyServerConfig {
        id: "emby-refresh-validate".into(),
        name: "MockEmby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "secret".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    };

    let opts = EmbyManualRefreshOptions {
        refresh_mode: None,
        replace_all_metadata: true,
        replace_all_images: false,
        sync_external_subtitles: false,
        extract_missing_media_info: false,
    };
    let summary = force_refresh_single_server(
        &dispatcher,
        &srv,
        "/mnt/anime/Show",
        "/mnt/anime/Show",
        opts,
    )
    .await
    .expect("refresh should succeed for valid IDs");
    assert!(summary.contains("12345"));
    assert!(summary.contains("a1b2c3d4-5678-90ab-cdef-1234567890ab"));

    let recorded = refresh_paths.lock().await.clone();
    assert_eq!(
        recorded,
        vec![
            "/emby/Items/12345/Refresh".to_string(),
            "/emby/Items/a1b2c3d4-5678-90ab-cdef-1234567890ab/Refresh".to_string(),
        ]
    );

    server.abort();
}

#[tokio::test]
async fn force_refresh_single_server_distinguishes_scan_files_and_refresh_metadata_modes() {
    use super::*;
    use axum::extract::State;
    use axum::http::{StatusCode, Uri};
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use tokio::sync::Mutex;

    let recorded_queries: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let app = Router::new()
        .route(
            "/emby/Items",
            get(|| async { Json(serde_json::json!({ "Items": [{ "Id": "show-42" }] })) }),
        )
        .route(
            "/emby/Items/:id/Refresh",
            post(
                |State(queries): State<Arc<Mutex<Vec<String>>>>, uri: Uri| async move {
                    queries
                        .lock()
                        .await
                        .push(uri.query().unwrap_or_default().to_string());
                    StatusCode::NO_CONTENT
                },
            ),
        )
        .with_state(Arc::clone(&recorded_queries));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let srv = EmbyServerConfig {
        id: "emby-modes".into(),
        name: "MockEmby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "secret".into(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    };

    let scan_msg = force_refresh_single_server(
        &dispatcher,
        &srv,
        "/mnt/anime/Show",
        "/mnt/anime/Show",
        EmbyManualRefreshOptions {
            refresh_mode: Some(EmbyManualRefreshMode::ScanFiles),
            replace_all_metadata: true,
            replace_all_images: true,
            sync_external_subtitles: false,
            extract_missing_media_info: false,
        },
    )
    .await
    .expect("scan_files should succeed");
    assert!(
        scan_msg.contains("扫描媒体库文件成功"),
        "expected scan_files success message, got: {}",
        scan_msg
    );

    let search_missing_msg = force_refresh_single_server(
        &dispatcher,
        &srv,
        "/mnt/anime/Show",
        "/mnt/anime/Show",
        EmbyManualRefreshOptions {
            refresh_mode: Some(EmbyManualRefreshMode::RefreshMetadata),
            replace_all_metadata: false,
            replace_all_images: false,
            sync_external_subtitles: false,
            extract_missing_media_info: false,
        },
    )
    .await
    .expect("refresh_metadata search-missing should succeed");
    assert!(
        search_missing_msg.contains("深度刷新成功"),
        "expected refresh_metadata success message, got: {}",
        search_missing_msg
    );

    let legacy_all_false_msg = force_refresh_single_server(
        &dispatcher,
        &srv,
        "/mnt/anime/Show",
        "/mnt/anime/Show",
        EmbyManualRefreshOptions::default(),
    )
    .await
    .expect("legacy all-false options should resolve to scan_files");
    assert!(
        legacy_all_false_msg.contains("扫描媒体库文件成功"),
        "expected legacy all-false to run scan_files, got: {}",
        legacy_all_false_msg
    );

    let queries = recorded_queries.lock().await.clone();
    assert_eq!(queries.len(), 3);
    assert!(
        queries[0].contains("MetadataRefreshMode=Default")
            && queries[0].contains("ImageRefreshMode=Default")
            && queries[0].contains("ReplaceAllMetadata=false")
            && queries[0].contains("ReplaceAllImages=false"),
        "scan_files must send Default/false flags, got: {}",
        queries[0]
    );
    assert!(
        queries[1].contains("MetadataRefreshMode=FullRefresh")
            && queries[1].contains("ImageRefreshMode=FullRefresh")
            && queries[1].contains("ReplaceAllMetadata=false")
            && queries[1].contains("ReplaceAllImages=false"),
        "refresh_metadata search-missing must send FullRefresh + false replace flags, got: {}",
        queries[1]
    );
    assert!(
        queries[2].contains("MetadataRefreshMode=Default")
            && queries[2].contains("ImageRefreshMode=Default")
            && queries[2].contains("ReplaceAllMetadata=false")
            && queries[2].contains("ReplaceAllImages=false"),
        "legacy all-false must default to scan_files, got: {}",
        queries[2]
    );

    server.abort();
}

#[test]
fn test_extract_media_specs_detects_combined_simplified_and_traditional_subtitles() {
    let combined_zh = serde_json::json!({
        "MediaSources": [{
            "MediaStreams": [
                { "Type": "Subtitle", "Language": "chi", "DisplayTitle": "简繁双语 (ASS)" },
                { "Type": "Audio", "Language": "jpn", "Codec": "aac" }
            ]
        }]
    });
    assert_eq!(
        extract_media_specs_from_emby_item(&combined_zh).language,
        "简繁字幕"
    );

    let combined_code = serde_json::json!({
        "MediaStreams": [
            { "Type": "Subtitle", "Language": "chi", "DisplayTitle": "CHS&CHT" }
        ]
    });
    assert_eq!(
        extract_media_specs_from_emby_item(&combined_code).language,
        "简繁字幕"
    );

    let generic_chi = serde_json::json!({
        "MediaStreams": [
            { "Type": "Subtitle", "Language": "chi", "DisplayTitle": "Chinese" }
        ]
    });
    assert_eq!(
        extract_media_specs_from_emby_item(&generic_chi).language,
        "简中字幕"
    );

    let traditional_only = serde_json::json!({
        "MediaStreams": [
            { "Type": "Subtitle", "Language": "chi", "DisplayTitle": "繁體中文 (CHT)" }
        ]
    });
    assert_eq!(
        extract_media_specs_from_emby_item(&traditional_only).language,
        "繁中字幕"
    );

    let audio_fallback = serde_json::json!({
        "MediaStreams": [
            { "Type": "Subtitle", "Language": "eng", "DisplayTitle": "English" },
            { "Type": "Audio", "Language": "jpn", "Codec": "flac" }
        ]
    });
    assert_eq!(
        extract_media_specs_from_emby_item(&audio_fallback).language,
        "日语"
    );
}

#[tokio::test]
async fn test_emby_client_normalize_path_and_test_emby_server_error_paths() {
    use super::client::{test_emby_server, EmbyClient};
    use crate::models::MediaServerType;
    use axum::{http::StatusCode, routing::get, Router};

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let empty_srv = EmbyServerConfig {
        id: "empty".into(),
        name: "Empty".into(),
        server_type: MediaServerType::Emby,
        enabled: true,
        host: "   ".into(),
        public_host: String::new(),
        api_key: String::new(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    };
    let err_empty = test_emby_server(&dispatcher, &empty_srv)
        .await
        .unwrap_err()
        .to_string();
    assert!(err_empty.contains("API Key"));

    let mut jf_srv = empty_srv.clone();
    jf_srv.server_type = MediaServerType::Jellyfin;
    jf_srv.host = "http://127.0.0.1:8096".into();
    jf_srv.api_key = "k".into();
    let jf_client = EmbyClient::from_server(&dispatcher, &jf_srv);
    assert_eq!(jf_client.normalize_path("/emby/Items"), "/Items");
    assert_eq!(jf_client.normalize_path("/emby"), "/");
    assert_eq!(jf_client.normalize_path("/System/Info"), "/System/Info");

    let app = Router::new().route(
        "/emby/System/Info",
        get(|| async { StatusCode::UNAUTHORIZED }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut failing_srv = empty_srv;
    failing_srv.host = format!("http://{}", addr);
    failing_srv.api_key = "bad-key".into();
    let err_401 = test_emby_server(&dispatcher, &failing_srv)
        .await
        .unwrap_err()
        .to_string();
    assert!(err_401.contains("HTTP 401"));

    handle.abort();
}

#[test]
fn test_library_item_id_validation_and_specs_consensus_and_episode_helpers() {
    use super::library::is_valid_emby_item_id;
    use super::specs::{apply_specs_to_card, specs_from_card, SpecsConsensus};
    use crate::integrations::notifications::EmbyMediaNotifyCard;
    use crate::models::ParsedMediaSpecs;

    assert!(!is_valid_emby_item_id(""));
    assert!(!is_valid_emby_item_id("   "));
    assert!(is_valid_emby_item_id("item_123-ABC"));
    assert!(is_valid_emby_item_id(&"a".repeat(128)));
    assert!(!is_valid_emby_item_id(&"a".repeat(129)));
    assert!(!is_valid_emby_item_id("../etc"));

    let mut consensus = SpecsConsensus::default();
    let s1 = ParsedMediaSpecs {
        resolution: "2160p".into(),
        source: "WEB-DL".into(),
        video_codec: "HEVC".into(),
        hdr_range: "HDR10".into(),
        bit_depth: "10bit".into(),
        audio_codec: "Atmos".into(),
        release_group: "GroupA".into(),
        language: "简中字幕".into(),
    };
    let mut s2 = s1.clone();
    s2.resolution = "2160P".into();
    s2.audio_codec = "AAC".into();
    consensus.fold(&s1);
    consensus.fold(&s2);
    assert!(!consensus.has_resolution_conflict());
    assert!(!consensus.has_release_group_conflict());
    assert!(consensus.has_any_conflict());
    let resolved = consensus.resolved_specs();
    assert_eq!(resolved.resolution, "2160p");
    assert_eq!(resolved.audio_codec, "");
    assert_eq!(resolved.release_group, "GroupA");

    // Resolution conflict clears all video/audio specs while keeping non-conflicting release_group.
    let mut s3 = s1.clone();
    s3.resolution = "1080p".into();
    consensus.fold(&s3);
    assert!(consensus.has_resolution_conflict());
    let after_res_conflict = consensus.resolved_specs();
    assert!(after_res_conflict.resolution.is_empty());
    assert!(after_res_conflict.source.is_empty());
    assert!(after_res_conflict.video_codec.is_empty());
    assert_eq!(after_res_conflict.release_group, "GroupA");

    let mut card = EmbyMediaNotifyCard::default();
    apply_specs_to_card(&mut card, s1.clone());
    assert_eq!(specs_from_card(&card).resolution, "2160p");
    assert_eq!(specs_from_card(&card).release_group, "GroupA");

    // Episode matching with season mismatch, empty targets, and multi-episode IndexNumberEnd span.
    let ep = serde_json::json!({
        "ParentIndexNumber": 2,
        "IndexNumber": 5,
        "IndexNumberEnd": 7
    });
    assert!(super::specs::episode_matches_target(&ep, Some(2), &[]));
    assert!(!super::specs::episode_matches_target(&ep, Some(1), &[5]));
    assert!(super::specs::episode_matches_target(&ep, Some(2), &[6]));
    assert!(!super::specs::episode_matches_target(&ep, Some(2), &[8]));
    let no_index = serde_json::json!({ "ParentIndexNumber": 2 });
    assert!(!super::specs::episode_matches_target(
        &no_index,
        Some(2),
        &[1]
    ));
}

#[tokio::test]
async fn test_subtitles_matching_and_strm_assistant_batch_outcomes() {
    use super::client::EmbyClient;
    use super::subtitles::{
        find_paired_strm_paths_for_subtitle, is_external_subtitle_path, parse_emby_video_target,
        run_strm_assistant_subtitle_batch,
    };
    use crate::models::MediaServerType;
    use axum::{
        extract::Query, http::StatusCode, response::IntoResponse, routing::post, Json, Router,
    };
    use serde_json::json;
    use std::collections::HashMap;

    assert!(parse_emby_video_target(&json!({})).is_none());
    assert!(parse_emby_video_target(&json!({ "Id": "   " })).is_none());

    for ext in [
        "a.ass", "a.SRT", "a.ssa", "a.sup", "a.vtt", "a.sub", "a.idx",
    ] {
        assert!(is_external_subtitle_path(ext), "expected subtitle: {ext}");
    }
    for non_sub in ["a.strm", "a.mkv", "a.nfo", "no_extension"] {
        assert!(!is_external_subtitle_path(non_sub));
    }

    let tmp = tempfile::tempdir().unwrap();
    let ep1_strm = tmp.path().join("Show.S01E01.strm");
    let ep10_strm = tmp.path().join("Show.S01E010.strm");
    let sub_zh = tmp.path().join("Show.S01E01.zh.ass");
    let sub_exact = tmp.path().join("Show.S01E01.srt");
    std::fs::write(&ep1_strm, "http://example/1").unwrap();
    std::fs::write(&ep10_strm, "http://example/10").unwrap();
    std::fs::write(&sub_zh, "sub").unwrap();
    std::fs::write(&sub_exact, "sub").unwrap();

    let paired_zh = find_paired_strm_paths_for_subtitle(&sub_zh.to_string_lossy());
    assert_eq!(paired_zh.len(), 1);
    assert!(paired_zh[0].ends_with("Show.S01E01.strm"));
    let paired_exact = find_paired_strm_paths_for_subtitle(&sub_exact.to_string_lossy());
    assert_eq!(paired_exact.len(), 1);
    assert!(find_paired_strm_paths_for_subtitle("/nonexistent/dir/a.ass").is_empty());

    let app = Router::new().route(
        "/emby/Items/SyncMediaInfo",
        post(|Query(q): Query<HashMap<String, String>>, Json(body): Json<serde_json::Value>| async move {
            match q.get("Id").map(String::as_str) {
                Some("ok-update") => {
                    if body.as_array().is_some_and(|a| a.is_empty()) {
                        (StatusCode::OK, Json(json!([{ "MediaSourceId": "ms1" }]))).into_response()
                    } else {
                        StatusCode::NO_CONTENT.into_response()
                    }
                }
                Some("ok-extract") => StatusCode::NO_CONTENT.into_response(),
                Some("not-found") => StatusCode::NOT_FOUND.into_response(),
                Some("err-500") => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                _ => (StatusCode::OK, Json(json!([]))).into_response(),
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let srv = EmbyServerConfig {
        id: "srv-sub".into(),
        name: "SubEmby".into(),
        server_type: MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "key".into(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: true,
        path_mappings: vec![],
    };
    let client = EmbyClient::from_server(&dispatcher, &srv);

    let make_target = |id: &str, with_stream: bool| {
        let streams = if with_stream {
            json!([
                { "Type": "Video" },
                { "Type": "Subtitle", "IsExternal": true, "Path": r"\media\show\ep01.zh.ass" }
            ])
        } else {
            json!([])
        };
        parse_emby_video_target(&json!({
            "Id": id,
            "MediaSources": [{ "MediaStreams": streams }]
        }))
        .expect("valid target")
    };

    let targets = vec![
        make_target("ok-update", true),
        make_target("skip-no-media", false),
        make_target("not-found", true),
        make_target("err-500", true),
    ];
    let summary = run_strm_assistant_subtitle_batch(&client, targets, false).await;
    assert_eq!(summary.updated, 1);
    assert_eq!(summary.skipped_no_media, 1);
    assert!(summary.unsupported_404);
    assert_eq!(summary.errors, 1);

    let extract_summary =
        run_strm_assistant_subtitle_batch(&client, vec![make_target("ok-extract", false)], true)
            .await;
    assert_eq!(extract_summary.extracted, 1);

    handle.abort();
}

#[tokio::test]
async fn test_notify_emby_changes_cancels_time_delay_on_shutdown() {
    use super::refresh::notify_emby_changes;
    use crate::models::{DownstreamChangeEvent, MediaServerType};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);
    let app = axum::Router::new().route(
        "/emby/Library/Media/Updated",
        axum::routing::post(move || {
            let hits = Arc::clone(&hits_srv);
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                axum::http::StatusCode::NO_CONTENT
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    dispatcher.set_shutdown_rx(shutdown_rx);

    let srv = EmbyServerConfig {
        id: "srv-delay-cancel".into(),
        name: "DelayEmby".into(),
        server_type: MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "key".into(),
        time_delay: 60,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    };
    let events = vec![DownstreamChangeEvent {
        action: "create".into(),
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: "Movies/Demo.strm".into(),
        local_path: "/media/Movies/Demo.strm".into(),
        file_size: 128,
    }];

    let disp_clone = dispatcher.clone();
    let task =
        tokio::spawn(async move { notify_emby_changes(&disp_clone, &[srv], &events, &[]).await });
    shutdown_tx.send_replace(true);
    let logs = tokio::time::timeout(Duration::from_millis(600), task)
        .await
        .expect("notify_emby_changes should cancel delay promptly on shutdown")
        .unwrap();
    assert!(logs.is_empty());
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    server.abort();
}

#[tokio::test]
async fn test_fetch_tmdb_cover_rejects_oversized_id_and_blocked_metadata_url() {
    use super::cover::fetch_tmdb_cover_bytes;

    let mut dispatcher = IntegrationDispatcher::new().unwrap();
    dispatcher.tmdb_api_base = Some("http://127.0.0.1:9".to_string());
    dispatcher.tmdb_image_base = Some("http://127.0.0.1:9".to_string());

    let oversized_id = "1".repeat(17);
    assert!(fetch_tmdb_cover_bytes(
        &dispatcher,
        &dispatcher.lan_client,
        "tmdb-key",
        "movie",
        &oversized_id,
        true,
    )
    .await
    .is_none());

    dispatcher.update_outbound_policy(true, &[]);
    assert!(fetch_tmdb_cover_bytes(
        &dispatcher,
        &dispatcher.lan_client,
        "tmdb-key",
        "movie",
        "12345",
        false,
    )
    .await
    .is_none());
}
