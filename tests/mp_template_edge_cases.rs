use strmflow::models::media::MediaActivityRecord;
use strmflow::models::mp_template::{
    build_activity_release_summary, parse_media_specs_with_templates,
};

const MOVIE_TPL: &str = "{{title}} ({{year}})/{{title}} ({{year}}) {{videoFormat}}{% if resourceType %}.{{resourceType}}{% endif %}{% if language %}.{{language}}{% endif %}{% if releaseGroup %}.{{releaseGroup}}{% endif %}{{fileExt}}";
const TV_TPL: &str = "{{title}} ({{year}})/Season {{season}}/{{title}} {{season_episode}} {{videoFormat}}{% if resourceType %}.{{resourceType}}{% endif %}{% if language %}.{{language}}{% endif %}{% if releaseGroup %}.{{releaseGroup}}{% endif %}{{fileExt}}";

#[test]
fn public_api_handles_unicode_windows_paths_and_json_serialization() {
    let res = parse_media_specs_with_templates(
        r"D:\Media\新番\葬送的芙莉莲 (2023)\Season 1\葬送的芙莉莲 S01E28 2160p.WEB-DL.简繁内封.VCB-Studio.mkv",
        "tv",
        MOVIE_TPL,
        TV_TPL,
    );
    assert_eq!(res.matched_by, "tv_template");
    assert_eq!(res.title, "葬送的芙莉莲");
    assert_eq!(res.season_episode, "S01E28");
    assert_eq!(res.specs.resolution, "2160p");
    assert_eq!(res.specs.source, "WEB-DL");
    assert_eq!(res.specs.language, "简繁内封");
    assert_eq!(res.specs.release_group, "VCB-Studio");
    assert_eq!(res.quality, "WEB-DL 2160p");

    let json = serde_json::to_value(&res).expect("MpTemplateParseResult serializes to JSON");
    assert_eq!(json["matched_by"], "tv_template");
    assert_eq!(json["season_episode"], "S01E28");
    assert_eq!(json["specs"]["release_group"], "VCB-Studio");
}

#[test]
fn public_api_gracefully_falls_back_on_malformed_and_oversized_templates() {
    let oversized = format!("{{{{title}}}} {}", "x".repeat(2048));
    let malformed = "{{}}";

    let res = parse_media_specs_with_templates(
        "Interstellar (2014) 2160p.REMUX.DV.WiKi.mkv",
        "movie",
        &oversized,
        malformed,
    );
    assert_eq!(res.matched_by, "regex_fallback");
    assert_eq!(res.specs.resolution, "2160p");
    assert_eq!(res.specs.source, "REMUX");
    assert_eq!(res.specs.hdr_range, "DoVi");
    assert_eq!(res.specs.release_group, "WiKi");
}

#[test]
fn public_api_nested_conditionals_and_filter_pipelines() {
    let complex_tpl = "{{title | replace('/', '-')}} ({{year}})/{{title | trim}} ({{year}}){% if videoFormat %} [{{videoFormat}}{% if videoCodec %} {{videoCodec}}{% endif %}]{% endif %}{% if releaseGroup %}-{{releaseGroup}}{% elif team %}.{{team}}{% else %}_RAW{% endif %}{{fileExt}}";

    let with_group = parse_media_specs_with_templates(
        "Spirited Away (2001) [1080p x265]-VCB-Studio.mkv",
        "movie",
        complex_tpl,
        "",
    );
    assert_eq!(with_group.matched_by, "movie_template");
    assert_eq!(with_group.title, "Spirited Away");
    assert_eq!(with_group.year, "2001");
    assert_eq!(with_group.specs.resolution, "1080p");
    assert_eq!(with_group.specs.video_codec, "HEVC");
    assert_eq!(with_group.specs.release_group, "VCB-Studio");

    let with_elif = parse_media_specs_with_templates(
        "Spirited Away (2001) [1080p].Moozzi2.mkv",
        "movie",
        complex_tpl,
        "",
    );
    assert_eq!(with_elif.matched_by, "movie_template");
    assert_eq!(with_elif.specs.resolution, "1080p");
    assert_eq!(with_elif.specs.release_group, "Moozzi2");

    let with_else =
        parse_media_specs_with_templates("Spirited Away (2001)_RAW.mkv", "movie", complex_tpl, "");
    assert_eq!(with_else.matched_by, "movie_template");
    assert_eq!(with_else.year, "2001");
    assert_eq!(with_else.specs.release_group, "");
}

#[test]
fn public_api_activity_release_summary_end_to_end() {
    let record = MediaActivityRecord {
        id: 10,
        created_at: "2026-12-26T00:00:00Z".into(),
        task_id: "task-1".into(),
        task_name: "Anime".into(),
        action: "added".into(),
        media_title: "Frieren".into(),
        episode_label: "S01E12 · 1080p".into(),
        file_name: "Frieren S01E12 1080p.WEB-DL.简日双语.Baha.strm".into(),
        rel_path: "Anime/Frieren/Season 1/Frieren S01E12 1080p.WEB-DL.简日双语.Baha.strm".into(),
        file_size: 128,
        meta_gc_count: 0,
        poster_url: None,
        emby_web_url: None,
        release_summary: None,
    };

    assert_eq!(
        build_activity_release_summary(&record, MOVIE_TPL, TV_TPL).as_deref(),
        Some("WEB-DL · 简日双语 · Baha")
    );
}
