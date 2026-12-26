use crate::models::media::strip_known_media_extension;

pub(in super::super) fn extract_stem(path_or_name: &str) -> &str {
    let trimmed = path_or_name.trim();
    let file_name = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    strip_known_media_extension(file_name)
}

pub(in super::super) fn format_season_episode_parts(season_raw: &str, episode_raw: &str) -> String {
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
        rest.parse::<u32>().map_or_else(
            |_| format!("{prefix_char}{}", rest.to_ascii_uppercase()),
            |num| format!("{prefix_char}{num:02}"),
        )
    };

    let season = format_part(season_raw, 'S', false);
    let episode = format_part(episode_raw, 'E', true);
    match (season.is_empty(), episode.is_empty()) {
        (false, false) => format!("{season}{episode}"),
        (true, false) => episode,
        (false, true) => season,
        (true, true) => String::new(),
    }
}
