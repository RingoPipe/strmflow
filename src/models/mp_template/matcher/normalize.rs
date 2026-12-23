use crate::models::media::strip_known_media_extension;

pub(super) fn extract_stem(path_or_name: &str) -> &str {
    let file_name = path_or_name
        .trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path_or_name.trim());
    strip_known_media_extension(file_name)
}

pub(super) fn format_season_episode_parts(season_raw: &str, episode_raw: &str) -> String {
    let format_part = |raw: &str, prefix_char: char, allow_ep_prefix: bool| -> String {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return String::new();
        }
        let rest = if allow_ep_prefix {
            trimmed
                .strip_prefix("EP")
                .or_else(|| trimmed.strip_prefix("Ep"))
                .or_else(|| trimmed.strip_prefix("eP"))
                .or_else(|| trimmed.strip_prefix("ep"))
                .or_else(|| trimmed.strip_prefix('E'))
                .or_else(|| trimmed.strip_prefix('e'))
                .unwrap_or(trimmed)
        } else {
            trimmed
                .strip_prefix(prefix_char)
                .or_else(|| trimmed.strip_prefix(prefix_char.to_ascii_lowercase()))
                .unwrap_or(trimmed)
        }
        .trim();
        if rest.is_empty() {
            return String::new();
        }
        if let Ok(num) = rest.parse::<u32>() {
            format!("{}{:02}", prefix_char, num)
        } else {
            format!("{}{}", prefix_char, rest.to_ascii_uppercase())
        }
    };

    let season = format_part(season_raw, 'S', false);
    let episode = format_part(episode_raw, 'E', true);
    match (season.is_empty(), episode.is_empty()) {
        (false, false) => format!("{}{}", season, episode),
        (true, false) => episode,
        (false, true) => season,
        (true, true) => String::new(),
    }
}
