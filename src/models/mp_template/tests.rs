use super::ast::extract_filename_template;
use super::cache::{TemplateRegexCache, MAX_TEMPLATE_LEN, TEMPLATE_REGEX_CACHE_CAP};
use super::compiler::{compile_filename_template, compile_filename_template_with_cache};
use super::matcher::{try_anchor_guided_template, try_apply_template};
use super::*;
use parking_lot::Mutex;
use std::sync::Arc;

const P_SERVER_MOVIE_TPL: &str = "{{title}} ({{year}})/{{title}} ({{year}}) {{videoFormat}}{% if resourceType %}.{{resourceType}}{% endif %}{% if language %}.{{language}}{% endif %}{% if releaseGroup %}.{{releaseGroup}}{% endif %}{{fileExt}}";
const P_SERVER_TV_TPL: &str = "{{title}} ({{year}})/Season {{season}}/{{title}} {{season_episode}} {{videoFormat}}{% if resourceType %}.{{resourceType}}{% endif %}{% if language %}.{{language}}{% endif %}{% if releaseGroup %}.{{releaseGroup}}{% endif %}{{fileExt}}";

#[test]
fn test_mp_template_parses_p_server_movie_and_tv_filenames() {
    let m = parse_media_specs_with_templates(
        "/mnt2/strm/pilipili/动画电影/2025/僕のヒーローアカデミア THE MOVIE ユアネクスト《A PIECE OF CAKE》 (2025)/僕のヒーローアカデミア THE MOVIE ユアネクスト《A PIECE OF CAKE》 (2025) 1080p.Moozzi2.strm",
        "movie",
        P_SERVER_MOVIE_TPL,
        P_SERVER_TV_TPL,
    );
    assert_eq!(m.matched_by, "movie_template");
    assert_eq!(m.specs.resolution, "1080p");
    assert_eq!(m.specs.release_group, "Moozzi2");
    assert_eq!(m.year, "2025");

    let tv1 = parse_media_specs_with_templates(
        "/mnt2/strm/pilipili2/动漫/药屋少女的呢喃 (2023)/Season 1/药屋少女的呢喃 S01E59 1080p.简日双语.喵萌奶茶屋.strm",
        "episode",
        P_SERVER_MOVIE_TPL,
        P_SERVER_TV_TPL,
    );
    assert_eq!(tv1.matched_by, "tv_template");
    assert_eq!(tv1.season_episode, "S01E59");
    assert_eq!(tv1.specs.resolution, "1080p");
    assert_eq!(tv1.specs.language, "简日双语");
    assert_eq!(tv1.specs.release_group, "喵萌奶茶屋");

    let tv2 = parse_media_specs_with_templates(
        "/mnt2/strm/pilipili2/动漫/弹珠汽水瓶里的千岁同学 (2025)/Season 1/弹珠汽水瓶里的千岁同学 S01E23 1080p.WEB-DL.Baha.strm",
        "episode",
        P_SERVER_MOVIE_TPL,
        P_SERVER_TV_TPL,
    );
    assert_eq!(tv2.matched_by, "tv_template");
    assert_eq!(tv2.specs.resolution, "1080p");
    assert_eq!(tv2.specs.source, "WEB-DL");
    assert_eq!(tv2.specs.release_group, "Baha");
    assert_eq!(tv2.quality, "WEB-DL 1080p");
}

#[test]
fn test_mp_template_parses_classic_hyphen_and_bracket_formats() {
    let tv_tpl = "{{title}}{% if year %} ({{year}}){% endif %}/Season {{season}}/{{title}} - {{season_episode}} - [{{videoFormat}}][{{resourceType}}][{{releaseGroup}}]{{fileExt}}";
    let res = parse_media_specs_with_templates(
        "葬送的芙莉莲 - S01E09 - [1080p][WEB-DL][小众新字幕组].strm",
        "episode",
        "",
        tv_tpl,
    );
    assert_eq!(res.matched_by, "tv_template");
    assert_eq!(res.specs.resolution, "1080p");
    assert_eq!(res.specs.source, "WEB-DL");
    assert_eq!(res.specs.release_group, "小众新字幕组");
}

#[test]
fn test_mp_template_falls_back_to_regex_when_unconfigured_or_unmatched() {
    let res = parse_media_specs_with_templates(
        "被流放的开挂魔术师讴歌随心所欲第二人生 S01E11 1080p.WEB-DL.LINETV.strm",
        "episode",
        "",
        "",
    );
    assert_eq!(res.matched_by, "regex_fallback");
    assert_eq!(res.specs.resolution, "1080p");
    assert_eq!(res.specs.source, "WEB-DL");
    assert_eq!(res.specs.release_group, "LINETV");
}

#[test]
fn test_build_activity_release_summary_uses_mp_template_and_graceful_fallback() {
    let make_rec = |action: &str, ep: &str, fname: &str| super::super::media::MediaActivityRecord {
        id: 1,
        created_at: "2026-12-16T07:00:00Z".into(),
        task_id: "t-1".into(),
        task_name: "新番连载2".into(),
        action: action.into(),
        media_title: "学生会也有洞!".into(),
        episode_label: ep.into(),
        file_name: fname.into(),
        rel_path: format!("新番连载2/{}", fname),
        file_size: 300_000_000,
        meta_gc_count: 0,
        poster_url: None,
        emby_web_url: None,
        release_summary: None,
    };

    // MP template configured: skips duplicate 1080p already in episode_label.
    let rec_mp = make_rec(
        "added",
        "S01E10 · 1080p",
        "学生会也有洞! S01E10 1080p.简繁内封.桜都字幕组.mkv",
    );
    assert_eq!(
        build_activity_release_summary(&rec_mp, P_SERVER_MOVIE_TPL, P_SERVER_TV_TPL).as_deref(),
        Some("简繁内封 · 桜都字幕组")
    );

    let rec_eff = make_rec(
        "added",
        "S01E11 · 1080p",
        "被流放的开挂魔术师讴歌随心所欲第二人生 S01E11 1080p.简繁特效.Crunchyroll@Nest.mkv",
    );
    assert_eq!(
        build_activity_release_summary(&rec_eff, P_SERVER_MOVIE_TPL, P_SERVER_TV_TPL).as_deref(),
        Some("简繁特效 · Crunchyroll@Nest")
    );

    // Unconfigured MP templates: falls back to built-in regex parser.
    let rec_fallback = make_rec(
        "added",
        "S01E10 · 1080p",
        "FX战士久留美 S01E10 1080p.WEB-DL.Crunchyroll.mkv",
    );
    assert_eq!(
        build_activity_release_summary(&rec_fallback, "", "").as_deref(),
        Some("WEB-DL · Crunchyroll")
    );

    // Movie without resolution in episode_label includes resolution in summary.
    let rec_movie = make_rec("added", "", "Dune (2024) 2160p.REMUX.DV.WiKi.mkv");
    assert_eq!(
        build_activity_release_summary(&rec_movie, "", "").as_deref(),
        Some("2160p · REMUX · DoVi · WiKi")
    );

    // Folder deletion returns None so directory name stays intact.
    let rec_folder = make_rec("folder_deleted", "", "Season 7");
    assert_eq!(
        build_activity_release_summary(&rec_folder, P_SERVER_MOVIE_TPL, P_SERVER_TV_TPL),
        None
    );

    // Plain filename without recognizable specs returns None for frontend dedup fallback.
    let rec_plain = make_rec("added", "", "extras.mkv");
    assert_eq!(build_activity_release_summary(&rec_plain, "", ""), None);
}

#[test]
fn test_compile_filename_template_reuses_cached_arc_handle() {
    let first = compile_filename_template(P_SERVER_MOVIE_TPL).expect("valid movie template");
    let second = compile_filename_template(P_SERVER_MOVIE_TPL).expect("cached movie template");
    assert!(Arc::ptr_eq(&first, &second));

    // Different directory prefix and whitespace normalize to the same cache key.
    let variant = format!(
        "  CustomDir/SubDir/{}  ",
        extract_filename_template(P_SERVER_MOVIE_TPL)
    );
    let third = compile_filename_template(&variant).expect("normalized template hit");
    assert!(Arc::ptr_eq(&first, &third));
}

#[test]
fn test_compile_filename_template_caches_negative_results() {
    let cache = Mutex::new(TemplateRegexCache::new(TEMPLATE_REGEX_CACHE_CAP));

    // Empty AST template produces None and is stored in the cache.
    assert!(compile_filename_template_with_cache(&cache, "{{}}").is_none());
    {
        let guard = cache.lock();
        assert_eq!(guard.entries.len(), 1);
        assert!(matches!(guard.entries.get("{{}}"), Some(None)));
    }
    assert!(compile_filename_template_with_cache(&cache, "dir/{{}}{{fileExt}}").is_none());
    assert_eq!(cache.lock().entries.len(), 1);

    // Oversized compiled regex (> 256 KiB) also caches None.
    let oversized_regex_tpl = "{{audioCodec}}".repeat(40);
    assert!(oversized_regex_tpl.len() <= MAX_TEMPLATE_LEN);
    assert!(compile_filename_template_with_cache(&cache, &oversized_regex_tpl).is_none());
    {
        let guard = cache.lock();
        assert_eq!(guard.entries.len(), 2);
        assert!(matches!(
            guard.entries.get(&oversized_regex_tpl),
            Some(None)
        ));
    }
}

#[test]
fn test_compile_filename_template_evicts_at_64_entry_cap() {
    let cache = Mutex::new(TemplateRegexCache::new(TEMPLATE_REGEX_CACHE_CAP));
    let mut handles = Vec::with_capacity(TEMPLATE_REGEX_CACHE_CAP);

    for i in 0..TEMPLATE_REGEX_CACHE_CAP {
        let tpl = format!("{{{{title}}}} ({}) {{{{videoFormat}}}}{{{{fileExt}}}}", i);
        let re = compile_filename_template_with_cache(&cache, &tpl).expect("compiled");
        handles.push((tpl, re));
    }
    assert_eq!(cache.lock().entries.len(), TEMPLATE_REGEX_CACHE_CAP);
    assert_eq!(cache.lock().order.len(), TEMPLATE_REGEX_CACHE_CAP);

    // Access entry 0 so entry 1 becomes the least-recently-used key.
    let refreshed_0 =
        compile_filename_template_with_cache(&cache, &handles[0].0).expect("entry 0 still cached");
    assert!(Arc::ptr_eq(&handles[0].1, &refreshed_0));

    // Inserting a 65th distinct template evicts entry 1 and keeps the cache capped at 64.
    let extra_tpl = "{{title}} (extra) {{videoFormat}}{{fileExt}}";
    assert!(compile_filename_template_with_cache(&cache, extra_tpl).is_some());
    {
        let guard = cache.lock();
        assert_eq!(guard.entries.len(), TEMPLATE_REGEX_CACHE_CAP);
        assert_eq!(guard.order.len(), TEMPLATE_REGEX_CACHE_CAP);
        assert!(guard
            .entries
            .contains_key(&extract_filename_template(&handles[0].0)));
        assert!(!guard
            .entries
            .contains_key(&extract_filename_template(&handles[1].0)));
    }

    // Recompiling the evicted entry produces a fresh Arc instance.
    let recompiled_1 =
        compile_filename_template_with_cache(&cache, &handles[1].0).expect("recompiled");
    assert!(!Arc::ptr_eq(&handles[1].1, &recompiled_1));
}

#[test]
fn test_mp_template_preserves_extensionless_release_group_and_handles_jinja_edge_cases() {
    let extensionless = parse_media_specs_with_templates(
        "Dune Part Two (2024) 1080p.Moozzi2",
        "movie",
        P_SERVER_MOVIE_TPL,
        P_SERVER_TV_TPL,
    );
    assert_eq!(extensionless.matched_by, "movie_template");
    assert_eq!(extensionless.specs.resolution, "1080p");
    assert_eq!(extensionless.specs.release_group, "Moozzi2");

    let trim_tpl = "{{title}} ({{year}})/{{title | replace('/', '-')}} ({{year}}) {{- videoFormat -}}{%- if resourceType -%}.{{- resourceType -}}{%- endif -%}{%- if releaseGroup -%}.{{- releaseGroup -}}{%- endif -%}{{- fileExt -}}";
    let trimmed = parse_media_specs_with_templates(
        "Interstellar (2014) 2160p.WEB-DL.WiKi.mkv",
        "movie",
        trim_tpl,
        "",
    );
    assert_eq!(trimmed.matched_by, "movie_template");
    assert_eq!(trimmed.title, "Interstellar");
    assert_eq!(trimmed.year, "2014");
    assert_eq!(trimmed.specs.resolution, "2160p");
    assert_eq!(trimmed.specs.source, "WEB-DL");
    assert_eq!(trimmed.specs.release_group, "WiKi");

    let movie_with_s1 = parse_media_specs_with_templates(
        "MS08 Team S10 Special (2025) 1080p.Moozzi2.strm",
        "movie",
        P_SERVER_MOVIE_TPL,
        "{{title}} {{videoFormat}}.{{releaseGroup}}{{fileExt}}",
    );
    assert_eq!(movie_with_s1.matched_by, "movie_template");
    assert_eq!(movie_with_s1.specs.release_group, "Moozzi2");

    let auto_movie = parse_media_specs_with_templates(
        "Galaxy S10 Documentary (2025) 1080p.Moozzi2.strm",
        "",
        P_SERVER_MOVIE_TPL,
        "{{title}} {{videoFormat}}.{{releaseGroup}}{{fileExt}}",
    );
    assert_eq!(auto_movie.matched_by, "movie_template");

    let auto_tv = parse_media_specs_with_templates(
        "药屋少女的呢喃 S01E59 1080p.WEB-DL.Baha.strm",
        "",
        P_SERVER_MOVIE_TPL,
        P_SERVER_TV_TPL,
    );
    assert_eq!(auto_tv.matched_by, "tv_template");
    assert_eq!(auto_tv.season_episode, "S01E59");
}

#[test]
fn test_mp_template_preserves_vcb_studio_across_dot_and_hyphen_templates() {
    // Dot-style template with VCB-Studio.
    let dot_res = parse_media_specs_with_templates(
        "葬送的芙莉莲 S01E01 1080p.BDRip.简繁内封.VCB-Studio.mkv",
        "episode",
        P_SERVER_MOVIE_TPL,
        P_SERVER_TV_TPL,
    );
    assert_eq!(dot_res.matched_by, "tv_template");
    assert_eq!(dot_res.specs.resolution, "1080p");
    assert_eq!(dot_res.specs.source, "BDRip");
    assert_eq!(dot_res.specs.language, "简繁内封");
    assert_eq!(dot_res.specs.release_group, "VCB-Studio");

    // Classic hyphen template with customization + -releaseGroup must NOT split .VCB-Studio.
    let custom_hyphen_tpl = "{{title}} ({{year}})/Season {{season}}/{{title}} {{season_episode}}{% if videoFormat %} {{videoFormat}}{% endif %}{% if customization %}.{{customization}}{% endif %}{% if releaseGroup %}-{{releaseGroup}}{% endif %}{{fileExt}}";
    let merged_res = parse_media_specs_with_templates(
        "葬送的芙莉莲 S01E01 1080p.VCB-Studio.mkv",
        "episode",
        "",
        custom_hyphen_tpl,
    );
    assert_eq!(merged_res.specs.resolution, "1080p");
    assert_eq!(merged_res.specs.release_group, "VCB-Studio");

    // Extra unmodeled tech tags (.x265.10bit) still match tv_template via anchor-guided layer.
    let extra_tags_res = parse_media_specs_with_templates(
        "葬送的芙莉莲 S01E01 1080p.x265.10bit.VCB-Studio.mkv",
        "episode",
        "",
        P_SERVER_TV_TPL,
    );
    assert_eq!(extra_tags_res.matched_by, "tv_template");
    assert_eq!(extra_tags_res.title, "葬送的芙莉莲");
    assert_eq!(extra_tags_res.season_episode, "S01E01");
    assert_eq!(extra_tags_res.specs.video_codec, "HEVC");
    assert_eq!(extra_tags_res.specs.bit_depth, "10bit");
    assert_eq!(extra_tags_res.specs.release_group, "VCB-Studio");

    // Missing un-guarded videoFormat in template still matches cleanly.
    let missing_res = parse_media_specs_with_templates(
        "药屋少女的呢喃 S03E10.简繁日内封.VCB-Studio.mkv",
        "episode",
        "",
        P_SERVER_TV_TPL,
    );
    assert_eq!(missing_res.matched_by, "tv_template");
    assert_eq!(missing_res.season_episode, "S03E10");
    assert_eq!(missing_res.specs.language, "简繁日内封");
    assert_eq!(missing_res.specs.release_group, "VCB-Studio");

    // Unguarded multi-field template with omitted middle fields & hyphenated title/group.
    let unguarded_tpl = "{{title}} - {{season_episode}} - {{videoFormat}}.{{resourceType}}.{{videoCodec}}.{{audioCodec}}-{{releaseGroup}}{{fileExt}}";
    let omitted_mid = parse_media_specs_with_templates(
        "Re:Zero - Starting Life - S01E01 - 1080p.x265-VCB-Studio.mkv",
        "episode",
        "",
        unguarded_tpl,
    );
    assert_eq!(omitted_mid.matched_by, "tv_template");
    assert_eq!(omitted_mid.title, "Re:Zero - Starting Life");
    assert_eq!(omitted_mid.season_episode, "S01E01");
    assert_eq!(omitted_mid.specs.resolution, "1080p");
    assert_eq!(omitted_mid.specs.video_codec, "HEVC");
    assert_eq!(omitted_mid.specs.release_group, "VCB-Studio");
}

#[test]
fn test_anchor_guided_movie_tail_with_leading_space_preserves_release_group() {
    let res = try_anchor_guided_template(
        P_SERVER_MOVIE_TPL,
        "Interstellar (2014) 2160p.WEB-DL.x265.VCB-Studio",
    )
    .expect("anchor-guided movie match");
    assert_eq!(res.1, "Interstellar");
    assert_eq!(res.2, "2014");
    assert_eq!(res.0.resolution, "2160p");
    assert_eq!(res.0.source, "WEB-DL");
    assert_eq!(res.0.video_codec, "HEVC");
    assert_eq!(res.0.release_group, "VCB-Studio");
}

#[test]
fn test_mp_template_composes_separate_season_and_episode_tokens() {
    let split_tpl =
        "{{title}} - S{{season}} - E{{episode}} {{videoFormat}}.{{releaseGroup}}{{fileExt}}";
    let res = parse_media_specs_with_templates(
        "葬送的芙莉莲 - S1 - E5 1080p.VCB-Studio.mkv",
        "episode",
        "",
        split_tpl,
    );
    assert_eq!(res.matched_by, "tv_template");
    assert_eq!(res.title, "葬送的芙莉莲");
    assert_eq!(res.season_episode, "S01E05");
    assert_eq!(res.specs.resolution, "1080p");
    assert_eq!(res.specs.release_group, "VCB-Studio");

    // Minimal template without specs or year still matches when season and episode compose.
    let minimal_tpl = "{{title}} {{season}} {{episode}}{{fileExt}}";
    let minimal =
        parse_media_specs_with_templates("One Piece s2 EP105.strm", "episode", "", minimal_tpl);
    assert_eq!(minimal.matched_by, "tv_template");
    assert_eq!(minimal.title, "One Piece");
    assert_eq!(minimal.season_episode, "S02E105");

    let ep_only_tpl = "{{title}} - {{episode}}{{fileExt}}";
    let ep_only =
        parse_media_specs_with_templates("OVA Special - E9.mkv", "episode", "", ep_only_tpl);
    assert_eq!(ep_only.matched_by, "tv_template");
    assert_eq!(ep_only.season_episode, "E09");

    let season_only_tpl = "{{title}} Season {{season}}{{fileExt}}";
    let season_only =
        parse_media_specs_with_templates("Arc Pack Season 3.mkv", "episode", "", season_only_tpl);
    assert_eq!(season_only.matched_by, "tv_template");
    assert_eq!(season_only.season_episode, "S03");
}

#[test]
fn test_mp_template_handles_if_elif_else_alternation_and_duplicate_captures() {
    let branch_tpl = "{% if cn_title %}CN_{{title}}{% elif(en_title) %}EN_{{en_title}}{% else %}ALT_{{original_title}}{% endif %} ({{year}}) {{videoFormat}}{% if releaseGroup %}.{{releaseGroup}}{% elif(team) %}-{{team}}{% else %}.PROPER{% endif %}{{fileExt}}";

    let branch_if =
        parse_media_specs_with_templates("CN_沙丘 (2024) 2160p.WiKi.mkv", "movie", branch_tpl, "");
    assert_eq!(branch_if.matched_by, "movie_template");
    assert_eq!(branch_if.title, "沙丘");
    assert_eq!(branch_if.year, "2024");
    assert_eq!(branch_if.specs.resolution, "2160p");
    assert_eq!(branch_if.specs.release_group, "WiKi");

    let branch_elif = parse_media_specs_with_templates(
        "EN_Dune (2024) 1080p-VCB-Studio.mkv",
        "movie",
        branch_tpl,
        "",
    );
    assert_eq!(branch_elif.matched_by, "movie_template");
    assert_eq!(branch_elif.title, "Dune");
    assert_eq!(branch_elif.specs.resolution, "1080p");
    assert_eq!(branch_elif.specs.release_group, "VCB-Studio");

    let branch_else = parse_media_specs_with_templates(
        "ALT_Dune Part Two (2024) 1080p.PROPER.mkv",
        "movie",
        branch_tpl,
        "",
    );
    assert_eq!(branch_else.matched_by, "movie_template");
    assert_eq!(branch_else.title, "Dune Part Two");
    assert_eq!(branch_else.specs.resolution, "1080p");
    assert_eq!(branch_else.specs.release_group, "");

    // Required alternation with else does not match when every branch is omitted.
    assert!(try_apply_template(branch_tpl, " (2024) 1080p.PROPER").is_none());

    // Optional alternation without else still matches when omitted.
    let opt_elif_tpl = "{{title}} ({{year}}){% if resourceType %}.{{resourceType}}{% elif(videoCodec) %}-{{videoCodec}}{% endif %}{{fileExt}}";
    let omitted =
        parse_media_specs_with_templates("Interstellar (2014).mkv", "movie", opt_elif_tpl, "");
    assert_eq!(omitted.matched_by, "movie_template");
    assert_eq!(omitted.title, "Interstellar");
    assert_eq!(omitted.year, "2014");

    // Empty branch inside if/else stays valid and acts as optional.
    let empty_branch_tpl =
        "{{title}} ({{year}}) {{videoFormat}}{% if raw %}{% else %}.{{releaseGroup}}{% endif %}{{fileExt}}";
    let with_group = parse_media_specs_with_templates(
        "Interstellar (2014) 2160p.WiKi.mkv",
        "movie",
        empty_branch_tpl,
        "",
    );
    assert_eq!(with_group.matched_by, "movie_template");
    assert_eq!(with_group.specs.release_group, "WiKi");

    let without_group = parse_media_specs_with_templates(
        "Interstellar (2014) 2160p.mkv",
        "movie",
        empty_branch_tpl,
        "",
    );
    assert_eq!(without_group.matched_by, "movie_template");
    assert_eq!(without_group.specs.release_group, "");
}
