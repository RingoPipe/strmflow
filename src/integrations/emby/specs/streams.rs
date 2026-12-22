use crate::models::{parse_media_specs_with_templates, ParsedMediaSpecs};

pub(in super::super) fn extract_media_specs_from_emby_item(
    item: &serde_json::Value,
) -> ParsedMediaSpecs {
    let streams = item
        .get("MediaSources")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|src| src.get("MediaStreams"))
        .or_else(|| item.get("MediaStreams"))
        .and_then(|v| v.as_array());
    match streams {
        Some(streams) => extract_media_specs_from_streams(streams),
        None => ParsedMediaSpecs::default(),
    }
}

pub(in super::super) fn extract_all_media_specs_from_emby_item(
    item: &serde_json::Value,
    media_kind: &str,
    mp_movie_tpl: &str,
    mp_tv_tpl: &str,
) -> Vec<ParsedMediaSpecs> {
    let item_path = item
        .get("Path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default();
    let parse_path = |path: &str| {
        if path.is_empty() {
            ParsedMediaSpecs::default()
        } else {
            parse_media_specs_with_templates(path, media_kind, mp_movie_tpl, mp_tv_tpl).specs
        }
    };

    if let Some(sources) = item.get("MediaSources").and_then(|v| v.as_array()) {
        if !sources.is_empty() {
            let mut list = Vec::with_capacity(sources.len());
            for src in sources {
                let mut specs = src
                    .get("MediaStreams")
                    .and_then(|v| v.as_array())
                    .map(|s| extract_media_specs_from_streams(s))
                    .unwrap_or_default();
                let src_path = src
                    .get("Path")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .unwrap_or(item_path);
                specs.merge_fallback(parse_path(src_path));
                list.push(specs);
            }
            return list;
        }
    }

    let mut specs = item
        .get("MediaStreams")
        .and_then(|v| v.as_array())
        .map(|s| extract_media_specs_from_streams(s))
        .unwrap_or_default();
    specs.merge_fallback(parse_path(item_path));
    if specs.resolution.is_empty()
        && specs.source.is_empty()
        && specs.video_codec.is_empty()
        && specs.hdr_range.is_empty()
        && specs.bit_depth.is_empty()
        && specs.audio_codec.is_empty()
        && specs.release_group.is_empty()
        && specs.language.is_empty()
    {
        Vec::new()
    } else {
        vec![specs]
    }
}

fn populate_video_stream_specs(st: &serde_json::Value, specs: &mut ParsedMediaSpecs) {
    let width = st.get("Width").and_then(|v| v.as_u64()).unwrap_or(0);
    let height = st.get("Height").and_then(|v| v.as_u64()).unwrap_or(0);
    if width >= 3600 || height >= 2000 {
        specs.resolution = "2160p".to_string();
    } else if width >= 1800 || height >= 1000 {
        specs.resolution = "1080p".to_string();
    } else if width >= 1200 || height >= 700 {
        specs.resolution = "720p".to_string();
    }
    let codec = st
        .get("Codec")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    specs.video_codec = match codec.as_str() {
        "hevc" | "h265" => "HEVC".to_string(),
        "h264" | "avc" => "AVC".to_string(),
        "av1" => "AV1".to_string(),
        "vp9" => "VP9".to_string(),
        other if !other.is_empty() => other.to_ascii_uppercase(),
        _ => String::new(),
    };
    let vrange = st
        .get("VideoRange")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let vrange_title = st
        .get("DisplayTitle")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let combined_hdr = format!("{} {}", vrange, vrange_title).to_ascii_lowercase();
    if combined_hdr.contains("dolby") || combined_hdr.contains("dovi") {
        specs.hdr_range = "DoVi".to_string();
    } else if combined_hdr.contains("hdr10+") {
        specs.hdr_range = "HDR10+".to_string();
    } else if combined_hdr.contains("hdr") {
        specs.hdr_range = "HDR".to_string();
    } else if combined_hdr.contains("hlg") {
        specs.hdr_range = "HLG".to_string();
    }
    if let Some(bd) = st.get("BitDepth").and_then(|v| v.as_u64()) {
        if bd >= 10 {
            specs.bit_depth = format!("{}bit", bd);
        }
    }
}

fn parse_audio_codec(st: &serde_json::Value) -> String {
    let codec = st
        .get("Codec")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let title = st
        .get("DisplayTitle")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if codec.contains("truehd") && title.contains("atmos") {
        "TrueHD Atmos".to_string()
    } else if codec.contains("truehd") {
        "TrueHD".to_string()
    } else if codec == "eac3" && title.contains("atmos") {
        "DDP Atmos".to_string()
    } else if codec == "eac3" {
        "DDP".to_string()
    } else if codec == "ac3" {
        "AC3".to_string()
    } else if codec == "flac" {
        "FLAC".to_string()
    } else if codec == "aac" {
        "AAC".to_string()
    } else if codec == "opus" {
        "Opus".to_string()
    } else if codec.starts_with("dts") {
        if title.contains("hd ma") {
            "DTS-HD MA".to_string()
        } else {
            "DTS".to_string()
        }
    } else {
        String::new()
    }
}

fn detect_language_from_streams(streams: &[serde_json::Value]) -> String {
    let mut sub_sc = false;
    let mut sub_tc = false;
    let mut audio_lang = String::new();
    for st in streams {
        let st_type = st.get("Type").and_then(|v| v.as_str()).unwrap_or_default();
        let lang = st
            .get("Language")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let title = st
            .get("DisplayTitle")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if st_type.eq_ignore_ascii_case("Subtitle") {
            let is_sc = title.contains("简")
                || title.contains("chs")
                || title.contains("simplified")
                || lang == "zh-cn";
            let is_tc = title.contains("繁")
                || title.contains("cht")
                || title.contains("traditional")
                || lang == "zh-tw";
            if is_sc {
                sub_sc = true;
            }
            if is_tc {
                sub_tc = true;
            }
            if !is_sc && !is_tc && matches!(lang.as_str(), "chi" | "zho" | "zh") {
                sub_sc = true;
            }
        } else if st_type.eq_ignore_ascii_case("Audio") && audio_lang.is_empty() {
            audio_lang = match lang.as_str() {
                "jpn" | "ja" => "日语".to_string(),
                "chi" | "zho" | "zh" | "cmn" => "国语".to_string(),
                "yue" => "粤语".to_string(),
                "eng" | "en" => "英语".to_string(),
                "kor" | "ko" => "韩语".to_string(),
                _ => String::new(),
            };
        }
    }
    match (sub_sc, sub_tc) {
        (true, true) => "简繁字幕".to_string(),
        (true, false) => "简中字幕".to_string(),
        (false, true) => "繁中字幕".to_string(),
        (false, false) => audio_lang,
    }
}

fn extract_media_specs_from_streams(streams: &[serde_json::Value]) -> ParsedMediaSpecs {
    let mut specs = ParsedMediaSpecs::default();
    for st in streams {
        let st_type = st.get("Type").and_then(|v| v.as_str()).unwrap_or_default();
        if st_type.eq_ignore_ascii_case("Video") && specs.video_codec.is_empty() {
            populate_video_stream_specs(st, &mut specs);
        } else if st_type.eq_ignore_ascii_case("Audio") && specs.audio_codec.is_empty() {
            specs.audio_codec = parse_audio_codec(st);
        }
    }

    if specs.language.is_empty() {
        specs.language = detect_language_from_streams(streams);
    }

    specs
}
