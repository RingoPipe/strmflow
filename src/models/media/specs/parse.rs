use super::super::language::extract_language_with_span;
use super::super::path::{is_season_folder, is_year_only_folder, strip_known_media_extension};
use super::super::release_group::extract_release_group_from_stem_with_anchor;
use super::super::types::ParsedMediaSpecs;
use super::audio::extract_audio_codec;
use super::source::extract_source;
use super::video::{extract_bit_depth, extract_hdr_range, extract_resolution, extract_video_codec};

pub(crate) fn parse_specs_from_text(scan: &str, extract_group: bool) -> ParsedMediaSpecs {
    let mut specs = ParsedMediaSpecs::default();
    let scan = scan.trim();
    if scan.is_empty() {
        return specs;
    }
    let mut max_span_end: Option<usize> = None;
    let mut record_end = |end: usize| {
        max_span_end = Some(max_span_end.map_or(end, |prev| prev.max(end)));
    };

    if let Some((res, end)) = extract_resolution(scan) {
        record_end(end);
        specs.resolution = res;
    }
    if let Some((source, end)) = extract_source(scan) {
        if let Some(end) = end {
            record_end(end);
        }
        specs.source = source;
    }
    if let Some((vcodec, end)) = extract_video_codec(scan) {
        record_end(end);
        specs.video_codec = vcodec;
    }

    let (hdr, hdr_end) = extract_hdr_range(scan);
    if let Some(end) = hdr_end {
        record_end(end);
    }
    specs.hdr_range = hdr;

    if let Some((bit_depth, end)) = extract_bit_depth(scan) {
        record_end(end);
        specs.bit_depth = bit_depth;
    }
    if let Some((audio, end)) = extract_audio_codec(scan) {
        record_end(end);
        specs.audio_codec = audio;
    }

    let (lang, lang_end) = extract_language_with_span(scan);
    if let Some(end) = lang_end {
        record_end(end);
    }
    specs.language = lang;

    if extract_group {
        specs.release_group = extract_release_group_from_stem_with_anchor(scan, max_span_end);
    }
    specs
}

/// Parses resolution, source, video codec, HDR range, bit depth, audio codec, and release group
/// from a media filename or path (filename stem takes priority over immediate parent folder).
pub fn parse_media_specs(path_or_name: &str) -> ParsedMediaSpecs {
    let norm = path_or_name.replace('\\', "/");
    let parts: Vec<&str> = norm
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let Some(&file_name) = parts.last() else {
        return ParsedMediaSpecs::default();
    };
    let stem = strip_known_media_extension(file_name);

    let mut specs = parse_specs_from_text(stem, true);
    if parts.len() >= 2 {
        let parent = parts[parts.len() - 2];
        if !is_season_folder(parent) && !is_year_only_folder(parent) {
            specs.merge_fallback(parse_specs_from_text(parent, false));
        } else if is_season_folder(parent) && parts.len() >= 3 {
            let grand = parts[parts.len() - 3];
            if !is_season_folder(grand) && !is_year_only_folder(grand) {
                specs.merge_fallback(parse_specs_from_text(grand, false));
            }
        }
    }
    specs
}
