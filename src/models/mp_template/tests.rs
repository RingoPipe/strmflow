use super::ast::{
    canonical_var_key, extract_filename_template, parse_template_nodes, template_mentions_var,
    TemplateNode,
};
use super::cache::{CacheLookup, TemplateRegexCache, MAX_TEMPLATE_LEN, TEMPLATE_REGEX_CACHE_CAP};
use super::compiler::{compile_filename_template, compile_filename_template_with_cache};
use super::matcher::{
    extract_stem, format_season_episode_parts, try_anchor_guided_template, try_apply_template,
};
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

#[test]
fn test_extract_filename_template_handles_paths_delimiters_and_file_ext_variants() {
    assert_eq!(extract_filename_template(""), "");
    assert_eq!(extract_filename_template("   \t\n  "), "");
    assert_eq!(extract_filename_template("{{fileExt}}"), "");
    assert_eq!(extract_filename_template("Movies/2025/{{fileExt}}"), "");
    assert_eq!(extract_filename_template("Movies/2025/"), "");

    // Windows backslashes normalize to forward slashes before segment splitting.
    assert_eq!(
        extract_filename_template(
            r"{{title}} ({{year}})\Season {{season}}\{{title}} {{season_episode}}{{fileExt}}"
        ),
        "{{title}} {{season_episode}}"
    );

    // Slashes inside {{...}} filters or {% ... %} tags do not split the filename segment.
    assert_eq!(
        extract_filename_template(
            "动漫/{{title}} ({{year}})/{{title | replace('/', '-')}}{% if a / b %}.{{videoFormat}}{% endif %}{{- file_ext -}}"
        ),
        "{{title | replace('/', '-')}}{% if a / b %}.{{videoFormat}}{% endif %}"
    );

    // Unclosed Jinja delimiter keeps subsequent slashes inside the filename segment.
    assert_eq!(
        extract_filename_template("dir/{{title | replace('/', '-')"),
        "{{title | replace('/', '-')"
    );

    // Non-fileExt trailing variables are preserved intact.
    assert_eq!(
        extract_filename_template("dir/{{title}} ({{year}}) {{releaseGroup}}"),
        "{{title}} ({{year}}) {{releaseGroup}}"
    );

    // Uppercase and spaced fileExt variants are stripped.
    assert_eq!(
        extract_filename_template("{{title}} {{videoFormat}}{{ FILE_EXT }}   "),
        "{{title}} {{videoFormat}}"
    );
}

#[test]
fn test_parse_template_nodes_handles_malformed_tags_stray_branches_and_nesting() {
    assert!(parse_template_nodes("").is_empty());

    // Pure literal emits a single Literal node.
    let pure_lit = parse_template_nodes("plain-text-only");
    assert_eq!(pure_lit.len(), 1);
    assert!(matches!(&pure_lit[0], TemplateNode::Literal(s) if s == "plain-text-only"));

    // Unclosed {{ and {% preserve trailing raw text as Literal nodes.
    let unclosed_var = parse_template_nodes("{{title}} {{unclosed");
    assert_eq!(unclosed_var.len(), 3);
    assert!(matches!(&unclosed_var[0], TemplateNode::Var(v) if v == "title"));
    assert!(matches!(&unclosed_var[2], TemplateNode::Literal(s) if s == "{{unclosed"));

    let unclosed_tag = parse_template_nodes("{{title}} {% if x");
    assert_eq!(unclosed_tag.len(), 3);
    assert!(matches!(&unclosed_tag[2], TemplateNode::Literal(s) if s == "{% if x"));

    // Empty, whitespace-only, filter-only, and dot-only expressions emit no Var node.
    assert!(parse_template_nodes("{{}}{{- -}}{{| upper}}{{.attr}}").is_empty());

    // Variable expressions strip attribute chains and filter pipelines.
    let filtered = parse_template_nodes("{{ title.strip | replace('/', '-') }}");
    assert_eq!(filtered.len(), 1);
    assert!(matches!(&filtered[0], TemplateNode::Var(v) if v == "title"));

    // Stray elif/else/endif and unknown tags (set/for) at root are safely ignored.
    let stray = parse_template_nodes(
        "{% set x = 1 %}{% elif y %}{% else %}{% endif %}{{title}}{% for i in a %}{% endfor %}",
    );
    assert_eq!(stray.len(), 1);
    assert!(matches!(&stray[0], TemplateNode::Var(v) if v == "title"));

    // Empty conditional blocks produce no Conditional node.
    assert!(
        parse_template_nodes("{% if a %}{% endif %}{% if b %}{% else %}{% endif %}").is_empty()
    );

    // Unclosed conditional auto-closes at EOF as optional (has_else = false).
    let unclosed_if = parse_template_nodes("{{title}}{% if a %}.{{videoFormat}}{% else %}.720p");
    assert_eq!(unclosed_if.len(), 2);
    assert!(matches!(
        &unclosed_if[1],
        TemplateNode::Conditional {
            branches,
            has_else: false
        } if branches.len() == 2
    ));

    // Nested conditionals with uppercase keywords parse cleanly.
    let nested = parse_template_nodes(
        "{{title}}{% IF a %}.{{resourceType}}{% IF(b) %}.{{language}}{% ENDIF %}{% ENDIF %}",
    );
    assert_eq!(nested.len(), 2);
    match &nested[1] {
        TemplateNode::Conditional { branches, has_else } => {
            assert!(!has_else);
            assert_eq!(branches.len(), 1);
            assert_eq!(branches[0].len(), 3);
            assert!(matches!(
                branches[0][2],
                TemplateNode::Conditional {
                    has_else: false,
                    ..
                }
            ));
        }
        other => panic!("expected Conditional node, got {other:?}"),
    }
}

#[test]
fn test_canonical_var_key_and_template_mentions_var_cover_all_aliases() {
    let cases = [
        ("title", Some("title")),
        ("en_title", Some("title")),
        ("originalTitle", Some("title")),
        ("original_name", Some("title")),
        ("NAME", Some("title")),
        ("year", Some("year")),
        ("season_episode", Some("season_episode")),
        ("seasonEpisode", Some("season_episode")),
        ("season", Some("season")),
        ("season_fmt", Some("season")),
        ("seasonYear", Some("season")),
        ("episode", Some("episode")),
        ("episode_fmt", Some("episode")),
        ("episodeTitle", Some("episode_title")),
        ("videoFormat", Some("video_format")),
        ("pix", Some("video_format")),
        ("resource_pix", Some("video_format")),
        ("resolution", Some("video_format")),
        ("resourceType", Some("resource_type")),
        ("edition", Some("resource_type")),
        ("source", Some("resource_type")),
        ("web_source", Some("resource_type")),
        ("videoCodec", Some("video_codec")),
        ("video_encode", Some("video_codec")),
        ("audioCodec", Some("audio_codec")),
        ("audio_encode", Some("audio_codec")),
        ("effect", Some("effect")),
        ("resourceEffect", Some("effect")),
        ("hdr", Some("effect")),
        ("bit_depth", Some("effect")),
        ("releaseGroup", Some("release_group")),
        ("resourceTeam", Some("release_group")),
        ("group", Some("release_group")),
        ("team", Some("release_group")),
        ("language", Some("language")),
        ("lang", Some("language")),
        ("subtitle", Some("language")),
        ("customization", Some("customization")),
        ("custom", Some("customization")),
        ("part", Some("ignored")),
        ("tmdbid", Some("ignored")),
        ("imdbid", Some("ignored")),
        ("fileExt", Some("ignored")),
        ("frameRate", Some("ignored")),
        ("fps", Some("ignored")),
        ("version", Some("ignored")),
        ("mediaType", Some("ignored")),
        ("unknown_field", None),
        ("", None),
        ("___", None),
    ];
    for (raw, expected) in cases {
        assert_eq!(canonical_var_key(raw), expected, "alias mismatch for {raw}");
    }

    assert!(!template_mentions_var("", "year"));
    assert!(!template_mentions_var("   ", "title"));
    // Variables present only in the directory prefix are not counted as filename vars.
    assert!(!template_mentions_var(
        "{{title}} ({{year}})/{{title}} {{season_episode}}{{fileExt}}",
        "year"
    ));
    // Nested conditional branches and variable aliases are detected.
    assert!(template_mentions_var(
        "{{title}}{% if a %}{% if b %}.{{pix}}{% endif %}{% endif %}{{fileExt}}",
        "video_format"
    ));
}

#[test]
fn test_cache_zero_cap_duplicate_insert_and_max_template_len_boundary() {
    let mut zero_cache = TemplateRegexCache::new(0);
    let sample = compile_filename_template("{{title}} ({{year}})").expect("compiled");
    let returned = zero_cache.insert("k".to_string(), Some(Arc::clone(&sample)));
    assert!(returned.as_ref().is_some_and(|r| Arc::ptr_eq(r, &sample)));
    assert!(matches!(zero_cache.get("k"), CacheLookup::Miss));
    assert!(zero_cache.entries.is_empty());

    // Re-inserting an existing key returns the existing entry and refreshes LRU order.
    let mut small = TemplateRegexCache::new(2);
    let r1 = compile_filename_template("{{title}} (1) {{year}}").expect("r1");
    let r2 = compile_filename_template("{{title}} (2) {{year}}").expect("r2");
    let r3 = compile_filename_template("{{title}} (3) {{year}}").expect("r3");
    small.insert("a".to_string(), Some(Arc::clone(&r1)));
    small.insert("b".to_string(), Some(Arc::clone(&r2)));
    let dup = small.insert("a".to_string(), Some(Arc::clone(&r3)));
    assert!(dup.as_ref().is_some_and(|r| Arc::ptr_eq(r, &r1)));
    // Inserting "c" should evict "b" because "a" was touched by the duplicate insert.
    small.insert("c".to_string(), Some(Arc::clone(&r3)));
    assert!(matches!(small.get("a"), CacheLookup::Hit(Some(_))));
    assert!(matches!(small.get("b"), CacheLookup::Miss));

    // MAX_TEMPLATE_LEN boundary: exact length compiles, +1 rejects without caching.
    let cache = Mutex::new(TemplateRegexCache::new(TEMPLATE_REGEX_CACHE_CAP));
    let prefix = "{{title}} ";
    let exact_len_tpl = format!("{prefix}{}", "a".repeat(MAX_TEMPLATE_LEN - prefix.len()));
    assert_eq!(exact_len_tpl.len(), MAX_TEMPLATE_LEN);
    assert!(compile_filename_template_with_cache(&cache, &exact_len_tpl).is_some());
    assert_eq!(cache.lock().entries.len(), 1);

    let over_len_tpl = format!("{exact_len_tpl}x");
    assert_eq!(over_len_tpl.len(), MAX_TEMPLATE_LEN + 1);
    assert!(compile_filename_template_with_cache(&cache, &over_len_tpl).is_none());
    assert_eq!(cache.lock().entries.len(), 1);
}

#[test]
fn test_compiler_handles_metacharacters_nested_conditionals_and_multi_episode() {
    // Regex metacharacters in literal template text are escaped properly.
    let meta_tpl = "{{title}} [{{year}}]+({{videoFormat}})${{releaseGroup}}{{fileExt}}";
    let res = parse_media_specs_with_templates(
        "Fate/Stay Night [2020]+(1080p)$VCB-Studio.mkv",
        "movie",
        meta_tpl,
        "",
    );
    assert_eq!(res.matched_by, "movie_template");
    assert_eq!(res.title, "Stay Night");
    assert_eq!(res.year, "2020");
    assert_eq!(res.specs.resolution, "1080p");
    assert_eq!(res.specs.release_group, "VCB-Studio");

    // Nested optional conditionals match full, partial, and omitted tails.
    let nested_tpl = "{{title}} {{season_episode}}{% if videoFormat %} {{videoFormat}}{% if resourceType %}.{{resourceType}}{% if releaseGroup %}.{{releaseGroup}}{% endif %}{% endif %}{% endif %}{{fileExt}}";
    let full = parse_media_specs_with_templates(
        "Frieren S01E01-E02 1080p.WEB-DL.Baha.mkv",
        "episode",
        "",
        nested_tpl,
    );
    assert_eq!(full.matched_by, "tv_template");
    assert_eq!(full.season_episode, "S01E01-E02");
    assert_eq!(full.specs.resolution, "1080p");
    assert_eq!(full.specs.source, "WEB-DL");
    assert_eq!(full.specs.release_group, "Baha");

    let partial =
        parse_media_specs_with_templates("Frieren S01E03~04 1080p.mkv", "episode", "", nested_tpl);
    assert_eq!(partial.matched_by, "tv_template");
    assert_eq!(partial.season_episode, "S01E03~04");
    assert_eq!(partial.specs.resolution, "1080p");

    let bare = parse_media_specs_with_templates("Frieren S01E05.mkv", "episode", "", nested_tpl);
    assert_eq!(bare.matched_by, "tv_template");
    assert_eq!(bare.season_episode, "S01E05");

    // Ignored and unknown template variables still match without capturing as specs.
    let ignored_tpl =
        "{{title}} ({{year}}) [tmdbid={{tmdbid}}] [{{customUnknown}}] {{videoFormat}}{{fileExt}}";
    let ignored = parse_media_specs_with_templates(
        "Dune (2021) [tmdbid=438631] [DirectorCut] 2160p.mkv",
        "movie",
        ignored_tpl,
        "",
    );
    assert_eq!(ignored.matched_by, "movie_template");
    assert_eq!(ignored.title, "Dune");
    assert_eq!(ignored.year, "2021");
    assert_eq!(ignored.specs.resolution, "2160p");
}

#[test]
fn test_normalize_extract_stem_and_format_season_episode_parts() {
    assert_eq!(extract_stem(""), "");
    assert_eq!(extract_stem("   "), "");
    assert_eq!(
        extract_stem(r"C:\Media\Anime\Frieren S01E01.MKV  "),
        "Frieren S01E01"
    );
    assert_eq!(
        extract_stem("/mnt/media/Dune (2024) 1080p.Moozzi2"),
        "Dune (2024) 1080p.Moozzi2"
    );
    assert_eq!(extract_stem("/mnt/media/sub.ass"), "sub");
    assert_eq!(extract_stem("notes.txt"), "notes.txt");

    assert_eq!(format_season_episode_parts("", ""), "");
    assert_eq!(format_season_episode_parts("S", "EP"), "");
    assert_eq!(format_season_episode_parts("s", "e"), "");
    assert_eq!(format_season_episode_parts("1", "5"), "S01E05");
    assert_eq!(format_season_episode_parts("S12", "Ep105"), "S12E105");
    assert_eq!(format_season_episode_parts("0", "0"), "S00E00");
    assert_eq!(format_season_episode_parts("s2", "eP7"), "S02E07");
    assert_eq!(format_season_episode_parts("S1", "01-02"), "S01E01-02");
    assert_eq!(format_season_episode_parts("sp", "ova"), "SPEOVA");
    assert_eq!(format_season_episode_parts("3", ""), "S03");
    assert_eq!(format_season_episode_parts("", "ep9"), "E09");
}

#[test]
fn test_anchor_guided_template_edge_cases() {
    // Separate season + episode template activates TV anchor matching.
    let split_tv_tpl = "{{title}} S{{season}}E{{episode}} {{videoFormat}}{{fileExt}}";
    let tv = try_anchor_guided_template(
        split_tv_tpl,
        "Frieren -_ S01E01-E02 1080p.x265.10bit.VCB-Studio",
    )
    .expect("split season+episode anchor match");
    assert_eq!(tv.1, "Frieren");
    assert_eq!(tv.3, "S01E01-E02");
    assert_eq!(tv.0.resolution, "1080p");
    assert_eq!(tv.0.video_codec, "HEVC");
    assert_eq!(tv.0.release_group, "VCB-Studio");

    // No recognizable specs after anchor returns None.
    assert!(try_anchor_guided_template(P_SERVER_TV_TPL, "Frieren S01E01").is_none());
    assert!(try_anchor_guided_template(P_SERVER_MOVIE_TPL, "Interstellar (2014)").is_none());

    // Year outside 1900-2099 does not match movie anchor.
    assert!(
        try_anchor_guided_template(P_SERVER_MOVIE_TPL, "Old Film (1899) 1080p.WEB-DL").is_none()
    );
    assert!(
        try_anchor_guided_template(P_SERVER_MOVIE_TPL, "Future Film (2100) 1080p.WEB-DL").is_none()
    );

    // Template without season/episode or year anchors returns None.
    assert!(try_anchor_guided_template(
        "{{title}} {{videoFormat}}{{fileExt}}",
        "Movie (2024) 1080p.WEB-DL"
    )
    .is_none());
}

#[test]
fn test_template_match_customization_language_routing_and_empty_guards() {
    // Customization extracts language only when explicit language slot is empty.
    let custom_tpl = "{{title}} ({{year}}) {{videoFormat}}{% if language %}.{{language}}{% endif %}{% if customization %}.{{customization}}{% endif %}{% if releaseGroup %}-{{releaseGroup}}{% endif %}{{fileExt}}";
    let custom_lang = parse_media_specs_with_templates(
        "Dune (2024) 2160p.简繁内封-WiKi.mkv",
        "movie",
        custom_tpl,
        "",
    );
    assert_eq!(custom_lang.matched_by, "movie_template");
    assert_eq!(custom_lang.specs.language, "简繁内封");
    assert_eq!(custom_lang.specs.release_group, "WiKi");

    // Customization with tech specs extracts them and does not join into release_group.
    let custom_tech = parse_media_specs_with_templates(
        "Dune (2024) 2160p.HDR10-WiKi.mkv",
        "movie",
        custom_tpl,
        "",
    );
    assert_eq!(custom_tech.matched_by, "movie_template");
    assert_eq!(custom_tech.specs.hdr_range, "HDR10");
    assert_eq!(custom_tech.specs.release_group, "WiKi");

    // Non-group tokens captured in releaseGroup are filtered out.
    let group_tpl = "{{title}} ({{year}}) {{videoFormat}}.{{releaseGroup}}{{fileExt}}";
    let filtered_group =
        try_apply_template(group_tpl, "Dune (2024) 2160p.x265").expect("year+res match");
    assert_eq!(filtered_group.0.release_group, "");

    // Template capturing only title with no specs, year, or season_episode returns None.
    assert!(try_apply_template("{{title}}{{fileExt}}", "plain_movie_name").is_none());

    // Media kind routing: "series" and "tv" prefer tv_template and cross-fallback to movie_template.
    let series_cross = parse_media_specs_with_templates(
        "Dune (2024) 2160p.WiKi.mkv",
        "series",
        P_SERVER_MOVIE_TPL,
        P_SERVER_TV_TPL,
    );
    assert_eq!(series_cross.matched_by, "movie_template");
    assert_eq!(series_cross.year, "2024");

    let movie_cross = parse_media_specs_with_templates(
        "Frieren S01E01 1080p.WEB-DL.Baha.mkv",
        "MOVIE",
        P_SERVER_MOVIE_TPL,
        P_SERVER_TV_TPL,
    );
    assert_eq!(movie_cross.matched_by, "tv_template");
    assert_eq!(movie_cross.season_episode, "S01E01");

    // Empty filename falls back cleanly without panicking.
    let empty_res = parse_media_specs_with_templates("", "", P_SERVER_MOVIE_TPL, P_SERVER_TV_TPL);
    assert_eq!(empty_res.matched_by, "regex_fallback");
    assert!(empty_res.specs.is_empty());
    assert!(empty_res.quality.is_empty());
    assert!(empty_res.media_specs.is_empty());
}

#[test]
fn test_build_activity_release_summary_rel_path_fallback_and_bit_depth() {
    let make_rec =
        |ep: &str, fname: &str, rel_path: &str| super::super::media::MediaActivityRecord {
            id: 2,
            created_at: "2026-12-26T00:00:00Z".into(),
            task_id: "t-2".into(),
            task_name: "Movies".into(),
            action: "added".into(),
            media_title: "Test".into(),
            episode_label: ep.into(),
            file_name: fname.into(),
            rel_path: rel_path.into(),
            file_size: 100,
            meta_gc_count: 0,
            poster_url: None,
            emby_web_url: None,
            release_summary: None,
        };

    // Both file_name and rel_path empty/whitespace returns None.
    assert_eq!(
        build_activity_release_summary(&make_rec("", "   ", "\t"), P_SERVER_MOVIE_TPL, ""),
        None
    );

    // Blank file_name falls back to rel_path and includes bit_depth when hdr_range is absent.
    let rel_fallback = make_rec(
        "s01e02 · 1080P",
        "   ",
        "Anime/Frieren S01E02 1080p.x265.10bit.VCB-Studio.mkv",
    );
    assert_eq!(
        build_activity_release_summary(&rel_fallback, P_SERVER_MOVIE_TPL, P_SERVER_TV_TPL)
            .as_deref(),
        Some("HEVC · 10bit · VCB-Studio")
    );

    // hdr_range takes precedence over bit_depth when both are present.
    let hdr_precedence = make_rec("", "Dune (2024) 2160p.WEB-DL.HEVC.10bit.HDR10.WiKi.mkv", "");
    assert_eq!(
        build_activity_release_summary(&hdr_precedence, "", "").as_deref(),
        Some("2160p · WEB-DL · HEVC · HDR10 · WiKi")
    );
}

#[test]
fn test_mp_template_jinja_comments_filtered_file_ext_and_tag_boundaries() {
    // Slashes inside Jinja2 comments do not split the filename segment, and filtered fileExt is stripped.
    assert_eq!(
        extract_filename_template(
            "Movies/{{title}} ({# year/comment #}{{year}}) {{videoFormat}}{{fileExt | lower}}"
        ),
        "{{title}} ({# year/comment #}{{year}}) {{videoFormat}}"
    );
    assert_eq!(
        extract_filename_template("Movies/{{title}} ({{year}}){{ file_ext.strip }}"),
        "{{title}} ({{year}})"
    );

    // Jinja2 comments are ignored during AST parsing and template matching.
    let comment_tpl =
        "{{title}} {# ignore / slash #}({{year}}) {{videoFormat}}{# trailing #}{{fileExt | lower}}";
    let parsed =
        parse_media_specs_with_templates("Interstellar (2014) 2160p.mkv", "movie", comment_tpl, "");
    assert_eq!(parsed.matched_by, "movie_template");
    assert_eq!(parsed.title, "Interstellar");
    assert_eq!(parsed.year, "2014");
    assert_eq!(parsed.specs.resolution, "2160p");

    // Unclosed Jinja2 comment preserves trailing text as a Literal node.
    let unclosed_comment = parse_template_nodes("{{title}} {# unclosed");
    assert_eq!(unclosed_comment.len(), 3);
    assert!(matches!(&unclosed_comment[2], TemplateNode::Literal(s) if s == "{# unclosed"));

    // Overlapping delimiters ({#}, {%}) must not match their own opener byte as a closer.
    let overlapping_unclosed_comment = parse_template_nodes("{#}");
    assert_eq!(overlapping_unclosed_comment.len(), 1);
    assert!(matches!(
        &overlapping_unclosed_comment[0],
        TemplateNode::Literal(s) if s == "{#}"
    ));

    let overlapping_closed_comment = parse_template_nodes("{#} comment #}{{title}}");
    assert_eq!(overlapping_closed_comment.len(), 1);
    assert!(matches!(
        &overlapping_closed_comment[0],
        TemplateNode::Var(v) if v == "title"
    ));

    let overlapping_unclosed_tag = parse_template_nodes("{%}");
    assert_eq!(overlapping_unclosed_tag.len(), 1);
    assert!(matches!(
        &overlapping_unclosed_tag[0],
        TemplateNode::Literal(s) if s == "{%}"
    ));

    // Tab-separated if/elif keywords work and non-exact endif_* tags do not close conditionals.
    let tab_nodes = parse_template_nodes(
        "{{title}}{% if\tresourceType %}.{{resourceType}}{% endif_fake %}{% elif\tvideoCodec %}-{{videoCodec}}{% endif %}",
    );
    assert_eq!(tab_nodes.len(), 2);
    assert!(matches!(
        &tab_nodes[1],
        TemplateNode::Conditional {
            branches,
            has_else: false
        } if branches.len() == 2
    ));

    // Variable names exceeding the 32-byte normalization buffer cleanly return None.
    assert_eq!(
        canonical_var_key("very_long_unknown_template_variable_name_over_32_chars"),
        None
    );
    assert_eq!(canonical_var_key("标题_title_中文"), Some("title"));
}
