use crate::integrations::notifications::EmbyMediaNotifyCard;

pub(in super::super) fn resolve_emby_play_url(card: &EmbyMediaNotifyCard) -> String {
    let pub_link = card.public_link.trim().trim_end_matches('/');
    if !(pub_link.starts_with("http://") || pub_link.starts_with("https://")) {
        return String::new();
    }
    let target_id = if !card.item_id.trim().is_empty() {
        card.item_id.trim()
    } else {
        card.series_id.trim()
    };
    if !target_id.is_empty() && !pub_link.contains("#!/item") {
        format!("{}/web/index.html#!/item?id={}", pub_link, target_id)
    } else {
        pub_link.to_string()
    }
}

pub(in super::super) fn resolve_emby_tmdb_url(card: &EmbyMediaNotifyCard) -> String {
    let tmdb = card.tmdb_id.trim();
    if !tmdb.is_empty() && tmdb.chars().all(|c| c.is_ascii_digit()) {
        let kind = if card.media_kind == "movie" {
            "movie"
        } else {
            "tv"
        };
        format!("https://www.themoviedb.org/{}/{}", kind, tmdb)
    } else {
        String::new()
    }
}

pub(in super::super) fn resolve_emby_imdb_url(card: &EmbyMediaNotifyCard) -> String {
    let imdb = card.imdb_id.trim();
    if imdb.starts_with("tt") && imdb.len() > 2 && imdb[2..].chars().all(|c| c.is_ascii_digit()) {
        format!("https://www.imdb.com/title/{}/", imdb)
    } else {
        String::new()
    }
}
