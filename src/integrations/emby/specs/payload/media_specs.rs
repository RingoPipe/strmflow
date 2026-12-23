use super::super::streams::extract_media_specs_from_emby_item;
use crate::models::{
    parse_media_specs, parse_media_specs_with_templates, MoviePilotConfig, ParsedMediaSpecs,
};

pub(super) fn resolve_media_specs(
    item: &serde_json::Value,
    item_path: &str,
    item_name: &str,
    media_kind: &str,
    mp: Option<&MoviePilotConfig>,
) -> ParsedMediaSpecs {
    let mut specs = extract_media_specs_from_emby_item(item);
    let (mp_movie_tpl, mp_tv_tpl) = mp
        .map(|m| (m.movie_rename_format.as_str(), m.tv_rename_format.as_str()))
        .unwrap_or(("", ""));
    if !mp_movie_tpl.trim().is_empty() || !mp_tv_tpl.trim().is_empty() {
        specs.merge_fallback(
            parse_media_specs_with_templates(item_path, media_kind, mp_movie_tpl, mp_tv_tpl).specs,
        );
        if specs.release_group.is_empty() {
            specs.merge_fallback(
                parse_media_specs_with_templates(item_name, media_kind, mp_movie_tpl, mp_tv_tpl)
                    .specs,
            );
        }
    } else {
        specs.merge_fallback(parse_media_specs(item_path));
        if specs.release_group.is_empty() {
            specs.merge_fallback(parse_media_specs(item_name));
        }
    }
    specs
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn resolve_media_specs_falls_back_to_path_and_item_name() {
        let item = json!({});
        let specs = resolve_media_specs(
            &item,
            "/media/Movie.2024.2160p.BluRay.HEVC.strm",
            "Movie.2024.2160p.BluRay.HEVC-TestGrp",
            "movie",
            None,
        );
        assert_eq!(specs.resolution, "2160p");
        assert_eq!(specs.release_group, "TestGrp");
    }
}
