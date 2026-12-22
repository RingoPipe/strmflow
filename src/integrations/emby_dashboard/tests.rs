use super::snapshot::dedup_poster_wall_items;
use crate::models::EmbyPosterItem;

fn make_item(id: &str, name: &str, item_type: &str, has_img: bool) -> EmbyPosterItem {
    EmbyPosterItem {
        server_id: "srv1".into(),
        server_name: "Emby".into(),
        emby_server_uid: "uid".into(),
        item_id: id.into(),
        name: name.into(),
        item_type: item_type.into(),
        year: Some(2020),
        rating: Some(8.3),
        child_count: Some(12),
        library_id: "lib1".into(),
        library_name: "国漫".into(),
        date_created: "2026-12-15T00:00:00Z".into(),
        has_primary_image: has_img,
        poster_url: has_img.then(|| format!("/api/emby/poster/srv1/{}", id)),
        emby_web_url: None,
    }
}

#[test]
fn dedup_keeps_newest_and_upgrades_missing_poster() {
    let items = vec![
        make_item("new-1", "武神主宰", "Series", false),
        make_item("other-1", "永夜之王", "Series", true),
        make_item("old-2", "武神主宰 (2020)", "Series", true),
        make_item("old-3", "武神主宰", "Series", true),
        make_item("movie-1", "武神主宰", "Movie", true),
    ];
    let deduped = dedup_poster_wall_items(items);
    assert_eq!(deduped.len(), 3);
    assert_eq!(deduped[0].item_id, "new-1");
    assert!(deduped[0].has_primary_image);
    assert_eq!(
        deduped[0].poster_url.as_deref(),
        Some("/api/emby/poster/srv1/old-2")
    );
    assert_eq!(deduped[1].item_id, "other-1");
    assert_eq!(deduped[2].item_id, "movie-1");
}
