use super::metrics::{enrich_media_activities, poster_cache_control, TitlePosterMap};
use super::types::{clamp_activity_limit, DashboardMediaQuery, EmbyPosterQuery, OverviewQuery};
use crate::integrations::IntegrationDispatcher;
use crate::models::MediaActivityRecord;

fn sample_activity(title: &str, action: &str) -> MediaActivityRecord {
    MediaActivityRecord {
        id: 1,
        created_at: "2026-01-01T00:00:00Z".into(),
        task_id: "t1".into(),
        task_name: "Task".into(),
        action: action.into(),
        media_title: title.into(),
        episode_label: String::new(),
        file_name: format!("{title}.2025.2160p.WEB-DL.H265.mkv"),
        rel_path: format!("{title}/{title}.mkv"),
        file_size: 1024,
        meta_gc_count: 0,
        poster_url: None,
        emby_web_url: None,
        release_summary: None,
    }
}

#[test]
fn test_clamp_activity_limit_bounds() {
    assert_eq!(clamp_activity_limit(None), 20);
    assert_eq!(clamp_activity_limit(Some(0)), 1);
    assert_eq!(clamp_activity_limit(Some(50)), 50);
    assert_eq!(clamp_activity_limit(Some(999)), 200);
}

#[test]
fn test_dashboard_query_defaults() {
    let overview: OverviewQuery = serde_json::from_str("{}").unwrap();
    assert!(!overview.summary);

    let media: DashboardMediaQuery = serde_json::from_str("{}").unwrap();
    assert!(media.include_emby);
    assert!(!media.force);
    assert_eq!(media.limit, None);

    let poster: EmbyPosterQuery = serde_json::from_str("{}").unwrap();
    assert_eq!(poster.tag, None);
}

#[test]
fn test_poster_cache_control_selection() {
    assert_eq!(
        poster_cache_control(Some("abc123")),
        "private, max-age=604800, immutable"
    );
    assert_eq!(
        poster_cache_control(None),
        "private, max-age=3600, stale-while-revalidate=600"
    );
}

#[test]
fn test_enrich_media_activities_applies_poster_and_release_summary() {
    let mut added = vec![sample_activity("Dune", "added")];
    let mut deleted = vec![sample_activity("Unknown Title", "deleted")];
    let mut posters = TitlePosterMap::new();
    posters.insert(
        IntegrationDispatcher::normalize_media_title_key("Dune"),
        (
            "/api/emby/poster/srv1/item1".into(),
            Some("https://emby.example/web/item1".into()),
        ),
    );

    enrich_media_activities(&mut added, &mut deleted, "", "", Some(&posters));

    assert_eq!(
        added[0].poster_url.as_deref(),
        Some("/api/emby/poster/srv1/item1")
    );
    assert_eq!(
        added[0].emby_web_url.as_deref(),
        Some("https://emby.example/web/item1")
    );
    assert!(added[0].release_summary.is_some());
    assert_eq!(deleted[0].poster_url, None);
    assert_eq!(deleted[0].emby_web_url, None);
}

#[test]
fn test_enrich_media_activities_without_poster_map_still_builds_release_summary() {
    let mut added = vec![sample_activity("Arrival", "added")];
    let mut deleted = vec![sample_activity("Interstellar", "deleted")];

    enrich_media_activities(&mut added, &mut deleted, "", "", None);

    assert!(added[0].release_summary.is_some());
    assert!(deleted[0].release_summary.is_some());
    assert_eq!(added[0].poster_url, None);
    assert_eq!(deleted[0].poster_url, None);
}
