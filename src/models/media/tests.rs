use super::path::{extract_episode_badge, strip_trailing_year_tag};
use super::*;

#[test]
fn test_parse_empty_and_slash_only_paths() {
    assert_eq!(
        parse_media_title_and_episode(""),
        (String::new(), String::new(), String::new())
    );
    assert_eq!(
        parse_media_title_and_episode("///"),
        (String::new(), String::new(), String::new())
    );
    assert_eq!(
        parse_media_title_and_episode("\\\\\\"),
        (String::new(), String::new(), String::new())
    );
}

#[test]
fn test_parse_series_with_season_year_and_quality() {
    let (title, ep, file) = parse_media_title_and_episode(
        "BanG.Dream!.YUME∞MITA (2026)/Season 1/BanG.Dream!.YUME∞MITA S01E13 1080p.mkv",
    );
    assert_eq!(title, "BanG.Dream!.YUME∞MITA");
    assert_eq!(ep, "S01E13 · 1080p");
    assert_eq!(file, "BanG.Dream!.YUME∞MITA S01E13 1080p.mkv");
}

#[test]
fn test_parse_windows_backslash_path_and_lowercase_episode() {
    let (title, ep, file) = parse_media_title_and_episode(
        r"Shows\Breaking Bad (2008)\Season 02\Breaking.Bad.s02e05.2160p.mkv",
    );
    assert_eq!(title, "Breaking Bad");
    assert_eq!(ep, "S02E05 · 2160p");
    assert_eq!(file, "Breaking.Bad.s02e05.2160p.mkv");
}

#[test]
fn test_parse_skips_season_special_sp_ova_short_s_and_year_folders() {
    let (title, ep, file) =
        parse_media_title_and_episode("Anime/Frieren (2023)/Specials/Frieren S00E01 720p.mp4");
    assert_eq!(title, "Frieren");
    assert_eq!(ep, "S00E01 · 720p");
    assert_eq!(file, "Frieren S00E01 720p.mp4");

    let (title2, ep2, file2) =
        parse_media_title_and_episode("Anime/Steins Gate (2011)/SP/OVA/S01/1905/clip.4K.mkv");
    assert_eq!(title2, "Steins Gate");
    assert_eq!(ep2, "2160p");
    assert_eq!(file2, "clip.4K.mkv");
}

#[test]
fn test_parse_falls_back_to_stem_when_all_parent_folders_skipped() {
    let (title, ep, file) = parse_media_title_and_episode("2025/Inception (2010).mkv");
    assert_eq!(title, "Inception");
    assert_eq!(ep, "");
    assert_eq!(file, "Inception (2010).mkv");
}

#[test]
fn test_parse_unicode_cjk_title_and_episode_without_quality() {
    let (title, ep, file) =
        parse_media_title_and_episode("动漫/葬送的芙莉莲 (2023)/Season 1/葬送的芙莉莲 S01E28.mkv");
    assert_eq!(title, "葬送的芙莉莲");
    assert_eq!(ep, "S01E28");
    assert_eq!(file, "葬送的芙莉莲 S01E28.mkv");
}

#[test]
fn test_strip_trailing_year_tag_edge_cases() {
    assert_eq!(strip_trailing_year_tag("Dune (2021)"), "Dune");
    assert_eq!(strip_trailing_year_tag("  Dune (2021)  "), "Dune");
    assert_eq!(
        strip_trailing_year_tag("The Office (US)"),
        "The Office (US)"
    );
    assert_eq!(strip_trailing_year_tag("(2021)"), "(2021)");
    assert_eq!(strip_trailing_year_tag("NoYear"), "NoYear");
}

#[test]
fn test_extract_episode_badge_variants() {
    assert_eq!(extract_episode_badge("Show.S01E02.1080p"), "S01E02 · 1080p");
    assert_eq!(extract_episode_badge("Show.s10e100.4K"), "S10E100 · 2160p");
    assert_eq!(extract_episode_badge("Show.S03E09"), "S03E09");
    assert_eq!(extract_episode_badge("Movie.2024.720p.BluRay"), "720p");
    assert_eq!(extract_episode_badge("Movie.2024.BluRay"), "");
}

#[test]
fn test_parse_media_specs_anime_fansub_and_cjk_brackets() {
    let s1 = parse_media_specs(
        "/media/动漫/葬送的芙莉莲 (2023)/Season 1/[NC-Raws] 葬送的芙莉莲 - 09 [Baha][WEB-DL][1080p][HEVC 10bit][AAC].mkv",
    );
    assert_eq!(s1.resolution, "1080p");
    assert_eq!(s1.source, "WEB-DL");
    assert_eq!(s1.video_codec, "HEVC");
    assert_eq!(s1.bit_depth, "10bit");
    assert_eq!(s1.audio_codec, "AAC");
    assert_eq!(s1.release_group, "NC-Raws");
    assert_eq!(s1.summary_line(), "1080p WEB-DL HEVC 10bit AAC");

    let s2 = parse_media_specs(
        "【幻樱字幕组】【4月新番】【葬送的芙莉莲】【09】【GB_MP4】【1920X1080】.mp4",
    );
    assert_eq!(s2.resolution, "1080p");
    assert_eq!(s2.release_group, "幻樱字幕组");
}

#[test]
fn test_parse_media_specs_pt_scene_and_no_false_positive_group() {
    let s1 = parse_media_specs(
        "/media/4K 动画电影/铃芽之旅 (2022)/Suzume.2022.2160p.UHD.BluRay.REMUX.HEVC.DoVi.TrueHD.Atmos-WiKi.mkv",
    );
    assert_eq!(s1.resolution, "2160p");
    assert_eq!(s1.source, "REMUX");
    assert_eq!(s1.video_codec, "HEVC");
    assert_eq!(s1.hdr_range, "DoVi");
    assert_eq!(s1.audio_codec, "TrueHD Atmos");
    assert_eq!(s1.release_group, "WiKi");
    assert_eq!(s1.summary_line(), "2160p REMUX HEVC DoVi TrueHD Atmos");

    let s2 = parse_media_specs("/media/4K Movies/Show (2024)/Show.2024.1080p.Blu-Ray.mkv");
    assert_eq!(s2.resolution, "1080p");
    assert_eq!(s2.source, "BluRay");
    assert_eq!(s2.release_group, "");

    let s3 = parse_media_specs("/mnt/strm/Aniup/Show (2024)/Season 1/S01E01.strm");
    assert!(s3.is_empty());
}

#[test]
fn test_parse_joint_release_groups_and_language_tags() {
    let s1 = parse_media_specs(
        "[BeanSub&FZSD&LoliHouse] 葬送的芙莉莲 - 09 [WebRip 1080p HEVC-10bit AAC][简繁日内封].mkv",
    );
    assert_eq!(s1.release_group, "BeanSub&FZSD&LoliHouse");
    assert_eq!(s1.language, "简繁日内封");
    assert_eq!(s1.quality_label(), "WEBRip 1080p");

    let s2 = parse_media_specs("Dune.Part.Two.2024.2160p.WEB-DL.H265.DDP5.1-ADWeb@MTeam.mkv");
    assert_eq!(s2.release_group, "ADWeb@MTeam");
    assert_eq!(s2.language, "");

    let s3 = parse_media_specs("[ANi] 葬送的芙莉莲 - 09 [1080P][Baha][WEB-DL][AAC AVC][CHT].mp4");
    assert_eq!(s3.release_group, "ANi");
    assert_eq!(s3.language, "繁中");

    let s4 = parse_media_specs("Movie.2024.2160p.BluRay.HEVC-WiKi.mkv");
    assert_eq!(s4.release_group, "WiKi");

    let s5 = parse_media_specs("Movie.2024.1080p.WEB-DL.H264.AAC-FRDS.mkv");
    assert_eq!(s5.release_group, "FRDS");

    let s6 = parse_media_specs(
        "Dune.2024.2160p.BluRay.HDR.DoVi.TrueHD.7.1.Atmos-ADWeb@M-Team[10.5GB].mkv",
    );
    assert_eq!(s6.release_group, "ADWeb@M-Team");
    assert_eq!(s6.hdr_range, "DoVi");
    assert_eq!(s6.audio_codec, "TrueHD Atmos");
    assert_eq!(s6.language, "");

    let s7 = parse_media_specs("/media/Show [1080p WEB-DL]/Season 1/S01E01.strm");
    assert_eq!(s7.quality_label(), "WEB-DL 1080p");
}

#[test]
fn test_parse_dot_separated_mp_release_groups_and_cjk_groups() {
    let s1 = parse_media_specs(
        "僕のヒーローアカデミア THE MOVIE ユアネクスト《A PIECE OF CAKE》 (2025) 1080p.Moozzi2.strm",
    );
    assert_eq!(s1.resolution, "1080p");
    assert_eq!(s1.release_group, "Moozzi2");

    let s2 = parse_media_specs("药屋少女的呢喃 S01E59 1080p.简日双语.喵萌奶茶屋.strm");
    assert_eq!(s2.resolution, "1080p");
    assert_eq!(s2.language, "简日双语");
    assert_eq!(s2.release_group, "喵萌奶茶屋");

    let s3 = parse_media_specs("弹珠汽水瓶里的千岁同学 S01E23 1080p.WEB-DL.Baha.strm");
    assert_eq!(s3.resolution, "1080p");
    assert_eq!(s3.source, "WEB-DL");
    assert_eq!(s3.release_group, "Baha");

    let s4 = parse_media_specs("幻想水浒传 S01E11 1080p.WEB-DL.LINETV.strm");
    assert_eq!(s4.release_group, "LINETV");

    let s5 = parse_media_specs("Dr.Strange.strm");
    assert_eq!(s5.release_group, "");

    let s6 = parse_media_specs("Dune (2024) 1080p.Moozzi2");
    assert_eq!(s6.resolution, "1080p");
    assert_eq!(s6.release_group, "Moozzi2");

    let s7 = parse_media_specs("Show S01E05.Moozzi2.mkv");
    assert_eq!(s7.release_group, "Moozzi2");

    let s8 = parse_media_specs("Galaxy S10.Ultra.mkv");
    assert_eq!(s8.release_group, "");

    let s9 = parse_media_specs("Model S0.Edition.strm");
    assert_eq!(s9.release_group, "");
}

#[test]
fn test_parse_hyphenated_anime_groups_and_vcb_studio_specs() {
    // Dot-delimited hyphenated release groups must NOT be truncated to their trailing word.
    let s1 = parse_media_specs("葬送的芙莉莲 S01E01 1080p.VCB-Studio.mkv");
    assert_eq!(s1.resolution, "1080p");
    assert_eq!(s1.release_group, "VCB-Studio");

    let s2 = parse_media_specs("葬送的芙莉莲 S01E01 1080p.BDRip.x265-VCB-Studio.mkv");
    assert_eq!(s2.source, "BDRip");
    assert_eq!(s2.video_codec, "HEVC");
    assert_eq!(s2.release_group, "VCB-Studio");

    let s3 = parse_media_specs("我的英雄学院 S00E13 1080p.简繁内封.DBD-Raws.mkv");
    assert_eq!(s3.language, "简繁内封");
    assert_eq!(s3.release_group, "DBD-Raws");

    let s3_eff = parse_media_specs(
        "被流放的开挂魔术师讴歌随心所欲第二人生 S01E11 1080p.简繁特效.Crunchyroll@Nest.mkv",
    );
    assert_eq!(s3_eff.resolution, "1080p");
    assert_eq!(s3_eff.language, "简繁特效");
    assert_eq!(s3_eff.release_group, "Crunchyroll@Nest");

    let s3_eff_in = parse_media_specs("动漫 S01E02 1080p.简繁特效内封.LoliHouse.mkv");
    assert_eq!(s3_eff_in.language, "简繁特效内封");
    assert_eq!(s3_eff_in.release_group, "LoliHouse");

    let s3_prefix_eff = parse_media_specs("动漫 S01E03 1080p.内封简繁特效.VCB-Studio.mkv");
    assert_eq!(s3_prefix_eff.language, "内封简繁特效");
    assert_eq!(s3_prefix_eff.release_group, "VCB-Studio");

    let s4 = parse_media_specs("[VCB-Studio] Sousou no Frieren [01][Ma10p_1080p][x265_2flac].mkv");
    assert_eq!(s4.release_group, "VCB-Studio");
    assert_eq!(s4.resolution, "1080p");
    assert_eq!(s4.bit_depth, "10bit");
    assert_eq!(s4.video_codec, "HEVC");
    assert_eq!(s4.audio_codec, "FLAC");

    let s5 = parse_media_specs("命运 奇异赝品 S01E01 1080p.Cr@Nest@ADWeb.mkv");
    assert_eq!(s5.release_group, "Cr@Nest@ADWeb");

    let s6 = parse_media_specs("世界尽头的圣骑士 S01E01 1080p.x265.7³ACG.mkv");
    assert_eq!(s6.video_codec, "HEVC");
    assert_eq!(s6.release_group, "7³ACG");

    let s7 = parse_media_specs("命运 奇异赝品 S01E01 1080p.简日双语内封.漫猫字幕社@猫恋汉化组.mkv");
    assert_eq!(s7.language, "简日双语内封");
    assert_eq!(s7.release_group, "漫猫字幕社@猫恋汉化组");

    let s8 = parse_media_specs("Show - S01E01 - 1080p - VCB-Studio.mkv");
    assert_eq!(s8.release_group, "VCB-Studio");

    let s9 = parse_media_specs("Movie 2024 2160p.BDRemux.HEVC10.DD+5.1-VCB-Studio.mkv");
    assert_eq!(s9.source, "REMUX");
    assert_eq!(s9.video_codec, "HEVC");
    assert_eq!(s9.bit_depth, "10bit");
    assert_eq!(s9.audio_codec, "DDP");
    assert_eq!(s9.release_group, "VCB-Studio");

    // Trailing revision tags (.v2 / .PROPER) and extra middle tags (60fps) do not break group.
    let s10 = parse_media_specs("葬送的芙莉莲 S01E01 1080p.VCB-Studio.v2.mkv");
    assert_eq!(s10.resolution, "1080p");
    assert_eq!(s10.release_group, "VCB-Studio");

    let s11 = parse_media_specs("葬送的芙莉莲 S01E01 1080p.WEB-DL.60fps.VCB-Studio.PROPER.mkv");
    assert_eq!(s11.source, "WEB-DL");
    assert_eq!(s11.release_group, "VCB-Studio");

    // Multi-hyphen titles and multi-hyphen groups both stay intact.
    let s12 = parse_media_specs("Re:Zero - Starting Life - S01E01 - 1080p - VCB-Studio.mkv");
    assert_eq!(s12.resolution, "1080p");
    assert_eq!(s12.release_group, "VCB-Studio");

    // Missing videoFormat (only S01E01 anchor + group) still extracts full VCB-Studio.
    let s13 = parse_media_specs("药屋少女的呢喃 S03E10.VCB-Studio.mkv");
    assert_eq!(s13.release_group, "VCB-Studio");
}

#[test]
fn test_episode_titles_after_se_and_residual_tech_prefixes() {
    // Space-separated CJK or English episode titles after SxxExx without tech/lang anchors
    // must not be treated as release groups.
    assert_eq!(
        parse_media_specs("葬送的芙莉莲 S01E01 冒险的终点.mkv").release_group,
        ""
    );
    assert_eq!(
        parse_media_specs("葬送的芙莉莲 - S01E01 - 冒险的终点.mkv").release_group,
        ""
    );
    assert_eq!(
        parse_media_specs("Breaking Bad S01E01 Pilot.mkv").release_group,
        ""
    );
    assert_eq!(
        parse_media_specs("Breaking Bad - S01E01 - Pilot.mkv").release_group,
        ""
    );

    // Leading whitespace before specs must not skew max_span_end byte offsets.
    let leading_space = parse_specs_from_text(" 2160p.WEB-DL.WiKi", true);
    assert_eq!(leading_space.resolution, "2160p");
    assert_eq!(leading_space.source, "WEB-DL");
    assert_eq!(leading_space.release_group, "WiKi");

    // Tech prefixes before hyphens inside residual tails are stripped while keeping group hyphens.
    let proper_group = parse_media_specs("葬送的芙莉莲 S01E01 1080p.PROPER-VCB-Studio.mkv");
    assert_eq!(proper_group.resolution, "1080p");
    assert_eq!(proper_group.release_group, "VCB-Studio");

    let lpcm_group = parse_media_specs("葬送的芙莉莲 S01E01 1080p.LPCM-DBD-Raws.mkv");
    assert_eq!(lpcm_group.resolution, "1080p");
    assert_eq!(lpcm_group.release_group, "DBD-Raws");
}

#[test]
fn test_media_activity_and_dashboard_serde_defaults_and_skip_none() {
    let raw = r#"{
        "created_at": "2026-01-01T00:00:00Z",
        "task_id": "t1",
        "task_name": "Anime",
        "action": "added",
        "media_title": "Frieren",
        "episode_label": "S01E01",
        "file_name": "Frieren S01E01.mkv",
        "rel_path": "Frieren/Season 1/Frieren S01E01.mkv",
        "file_size": 1024,
        "meta_gc_count": 0
    }"#;
    let rec: MediaActivityRecord =
        serde_json::from_str(raw).expect("MediaActivityRecord should default optional fields");
    assert_eq!(rec.id, 0);
    assert!(rec.poster_url.is_none());
    assert!(rec.emby_web_url.is_none());
    assert!(rec.release_summary.is_none());

    let serialized = serde_json::to_value(&rec).expect("record should serialize");
    assert!(serialized.get("release_summary").is_none());
    assert!(serialized
        .get("poster_url")
        .is_some_and(serde_json::Value::is_null));
    assert!(serialized
        .get("emby_web_url")
        .is_some_and(serde_json::Value::is_null));

    let mut with_summary = rec;
    with_summary.id = 42;
    with_summary.release_summary = Some("1080p WEB-DL HEVC".to_string());
    let serialized_with = serde_json::to_value(&with_summary).expect("record should serialize");
    assert_eq!(
        serialized_with
            .get("release_summary")
            .and_then(serde_json::Value::as_str),
        Some("1080p WEB-DL HEVC")
    );

    let default_resp = DashboardMediaResp::default();
    assert!(!default_resp.emby_connected);
    assert!(default_resp.emby_summaries.is_empty());
    assert!(default_resp.latest_items.is_empty());
    assert!(default_resp.recent_added.is_empty());
    assert!(default_resp.recent_deleted.is_empty());
    assert_eq!(default_resp.today_added_count, 0);
    assert_eq!(default_resp.today_deleted_count, 0);

    let full_resp = DashboardMediaResp {
        emby_connected: true,
        emby_summaries: vec![EmbyLibrarySummary {
            server_id: "srv-1".to_string(),
            server_name: "Home Emby".to_string(),
            public_host: "https://emby.example.com".to_string(),
            emby_server_uid: "uid-1".to_string(),
            movie_count: 100,
            series_count: 20,
            episode_count: 500,
            libraries: vec![EmbyLibraryBrief {
                name: "Anime".to_string(),
                item_id: "lib-1".to_string(),
                locations: vec!["/media/anime".to_string()],
            }],
        }],
        latest_items: vec![EmbyPosterItem {
            server_id: "srv-1".to_string(),
            server_name: "Home Emby".to_string(),
            emby_server_uid: "uid-1".to_string(),
            item_id: "item-1".to_string(),
            name: "Frieren".to_string(),
            item_type: "Series".to_string(),
            year: Some(2023),
            rating: Some(9.1),
            child_count: Some(28),
            library_id: "lib-1".to_string(),
            library_name: "Anime".to_string(),
            date_created: "2026-01-01T00:00:00Z".to_string(),
            has_primary_image: true,
            poster_url: Some("https://emby.example.com/poster.jpg".to_string()),
            emby_web_url: None,
        }],
        recent_added: vec![with_summary],
        recent_deleted: Vec::new(),
        today_added_count: 1,
        today_deleted_count: 0,
    };
    let roundtrip: DashboardMediaResp =
        serde_json::from_str(&serde_json::to_string(&full_resp).unwrap()).unwrap();
    assert!(roundtrip.emby_connected);
    assert_eq!(roundtrip.emby_summaries[0].libraries[0].name, "Anime");
    assert_eq!(roundtrip.latest_items[0].year, Some(2023));
    assert_eq!(roundtrip.latest_items[0].rating, Some(9.1));
    assert_eq!(roundtrip.recent_added[0].id, 42);
}

#[test]
fn test_parsed_media_specs_helpers_and_merge_fallback() {
    let empty = ParsedMediaSpecs::default();
    assert!(empty.is_empty());
    assert!(empty.video_tokens().is_empty());
    assert!(empty.spec_tokens().is_empty());
    assert_eq!(empty.quality_label(), "");
    assert_eq!(empty.video_summary_line(), "");
    assert_eq!(empty.summary_line(), "");

    let single_fields = [
        ParsedMediaSpecs {
            resolution: "1080p".into(),
            ..Default::default()
        },
        ParsedMediaSpecs {
            source: "WEB-DL".into(),
            ..Default::default()
        },
        ParsedMediaSpecs {
            video_codec: "HEVC".into(),
            ..Default::default()
        },
        ParsedMediaSpecs {
            hdr_range: "DoVi".into(),
            ..Default::default()
        },
        ParsedMediaSpecs {
            bit_depth: "10bit".into(),
            ..Default::default()
        },
        ParsedMediaSpecs {
            audio_codec: "FLAC".into(),
            ..Default::default()
        },
        ParsedMediaSpecs {
            release_group: "WiKi".into(),
            ..Default::default()
        },
        ParsedMediaSpecs {
            language: "简繁".into(),
            ..Default::default()
        },
    ];
    for spec in &single_fields {
        assert!(!spec.is_empty());
    }

    assert_eq!(single_fields[0].quality_label(), "1080p");
    assert_eq!(single_fields[1].quality_label(), "WEB-DL");

    let with_hdr_and_depth = ParsedMediaSpecs {
        resolution: "2160p".into(),
        source: "REMUX".into(),
        video_codec: "HEVC".into(),
        hdr_range: "HDR10+".into(),
        bit_depth: "10bit".into(),
        audio_codec: "TrueHD Atmos".into(),
        release_group: "WiKi".into(),
        language: "简繁".into(),
    };
    assert_eq!(
        with_hdr_and_depth.video_tokens(),
        vec!["2160p", "HEVC", "HDR10+"]
    );
    assert_eq!(with_hdr_and_depth.video_summary_line(), "2160p HEVC HDR10+");
    assert_eq!(
        with_hdr_and_depth.spec_tokens(),
        vec!["2160p", "REMUX", "HEVC", "HDR10+", "TrueHD Atmos"]
    );
    assert_eq!(with_hdr_and_depth.quality_label(), "REMUX 2160p");

    let with_depth_only = ParsedMediaSpecs {
        resolution: "1080p".into(),
        video_codec: "HEVC".into(),
        bit_depth: "10bit".into(),
        ..Default::default()
    };
    assert_eq!(
        with_depth_only.video_tokens(),
        vec!["1080p", "HEVC", "10bit"]
    );

    let mut primary = ParsedMediaSpecs {
        resolution: "1080p".into(),
        audio_codec: "AAC".into(),
        ..Default::default()
    };
    primary.merge_fallback(with_hdr_and_depth.clone());
    assert_eq!(primary.resolution, "1080p");
    assert_eq!(primary.audio_codec, "AAC");
    assert_eq!(primary.source, "REMUX");
    assert_eq!(primary.video_codec, "HEVC");
    assert_eq!(primary.hdr_range, "HDR10+");
    assert_eq!(primary.bit_depth, "10bit");
    assert_eq!(primary.release_group, "WiKi");
    assert_eq!(primary.language, "简繁");

    let roundtrip: ParsedMediaSpecs =
        serde_json::from_str(&serde_json::to_string(&primary).unwrap()).unwrap();
    assert_eq!(roundtrip, primary);
}

#[test]
fn test_language_extraction_cjk_and_ascii_bracket_combinations() {
    assert_eq!(extract_language_from_text(""), "");
    assert_eq!(extract_language_from_text("   "), "");
    assert_eq!(extract_language_from_text("Movie 1080p CHS CHT"), "");
    assert_eq!(extract_language_from_text("Movie [10.5GB][4GB]"), "");
    assert_eq!(extract_language_from_text("Movie [WEB-DL][CHS-CHT]"), "");
    assert_eq!(extract_language_from_text("Movie [JPN]"), "");

    assert_eq!(extract_language_from_text("Show [CHS]"), "简中");
    assert_eq!(extract_language_from_text("Show [SC]"), "简中");
    assert_eq!(extract_language_from_text("Show 【GB_MP4】"), "");
    assert_eq!(extract_language_from_text("Show 【GB_ASS】"), "简中");
    assert_eq!(extract_language_from_text("Show [CHT]"), "繁中");
    assert_eq!(extract_language_from_text("Show [BIG5]"), "繁中");
    assert_eq!(extract_language_from_text("Show 【TC】"), "繁中");
    assert_eq!(extract_language_from_text("Show [CHS&CHT]"), "简繁");
    assert_eq!(extract_language_from_text("Show [CHS][CHT]"), "简繁");
    assert_eq!(extract_language_from_text("Show [JPSC]"), "简日双语");
    assert_eq!(extract_language_from_text("Show [JPTC]"), "繁日双语");
    assert_eq!(extract_language_from_text("Show [SC/JP]"), "简日双语");
    assert_eq!(extract_language_from_text("Show [TC|JPN]"), "繁日双语");
    assert_eq!(extract_language_from_text("Show [CHS+CHT+JPN]"), "简繁日");

    assert_eq!(
        extract_language_from_text("Show 内嵌中英字幕 [CHT]"),
        "内嵌中英字幕"
    );
    assert_eq!(
        extract_language_from_text("Show 外挂简中软字幕"),
        "外挂简中软字幕"
    );
    assert_eq!(extract_language_from_text("Show 国粤双语"), "国粤双语");
    assert_eq!(
        extract_language_from_text("Show 简繁英双语内封"),
        "简繁英双语内封"
    );
}

#[test]
fn test_path_helpers_extensions_season_tokens_and_boundaries() {
    assert_eq!(
        strip_known_media_extension("  Movie.2024.MKV  "),
        "Movie.2024"
    );
    assert_eq!(strip_known_media_extension("Episode.STRM"), "Episode");
    assert_eq!(strip_known_media_extension("Episode.ass"), "Episode");
    assert_eq!(strip_known_media_extension("Episode.vtt"), "Episode");
    assert_eq!(
        strip_known_media_extension("Movie.2024.nfo"),
        "Movie.2024.nfo"
    );
    assert_eq!(strip_known_media_extension(".mkv"), ".mkv");

    assert!(path::is_season_episode_token("S01E01"));
    assert!(path::is_season_episode_token(" s1e0001 "));
    assert!(path::is_season_episode_token("S01E01-E02"));
    assert!(path::is_season_episode_token("S12E10~12"));
    assert!(!path::is_season_episode_token("S001E01"));
    assert!(!path::is_season_episode_token("S01E12345"));
    assert!(!path::is_season_episode_token("Show S01E01"));

    assert!(contains_season_episode_token("Show.S01E02.mkv"));
    assert!(contains_season_episode_token("[S1E9]"));
    assert!(!contains_season_episode_token("AS01E02"));
    assert!(!contains_season_episode_token("S01E02B"));

    assert!(path::is_season_folder("Season 1"));
    assert!(path::is_season_folder("Specials"));
    assert!(path::is_season_folder("SP"));
    assert!(path::is_season_folder("OVA"));
    assert!(path::is_season_folder("S1"));
    assert!(path::is_season_folder("S01"));
    assert!(!path::is_season_folder("S001"));
    assert!(!path::is_season_folder("s01"));
    assert!(!path::is_season_folder("S1A"));

    assert!(path::is_year_only_folder("2024"));
    assert!(!path::is_year_only_folder("202"));
    assert!(!path::is_year_only_folder("20245"));
    assert!(!path::is_year_only_folder("202a"));

    assert_eq!(strip_trailing_year_tag("A (2024)"), "A");
    assert_eq!(strip_trailing_year_tag("X(2024)"), "X(2024)");
    assert_eq!(strip_trailing_year_tag("Movie (202x)"), "Movie (202x)");
    assert_eq!(strip_trailing_year_tag("Movie (999)"), "Movie (999)");

    assert_eq!(extract_episode_badge("S1E1"), "");
    assert_eq!(extract_episode_badge("S01E1"), "S01E1");
    assert_eq!(
        extract_episode_badge("Star S02E03 2160p 1080p"),
        "S02E03 · 2160p"
    );
}

#[test]
fn test_specs_all_resolutions_codecs_hdr_priority_bit_depth_audio_and_source() {
    let cases = [
        (
            "Show 4320p AV1 12-bit Opus TVRip",
            "8K",
            "TVRip",
            "AV1",
            "",
            "12bit",
            "Opus",
        ),
        (
            "Show 3840x2160 UHD.BluRay H.265 HDR10+ 10-bit DTS-HD.MA",
            "2160p",
            "UHD BluRay",
            "HEVC",
            "HDR10+",
            "10bit",
            "DTS-HD MA",
        ),
        (
            "Show 1440p BDMV VP9 HDR10 8-bit DTS-X",
            "1440p",
            "BDMV",
            "VP9",
            "HDR10",
            "8bit",
            "DTS:X",
        ),
        (
            "Show 1080i HDTV VC-1 HLG Hi10p E-AC-3",
            "1080i",
            "HDTV",
            "VC-1",
            "HLG",
            "10bit",
            "EAC3",
        ),
        (
            "Show 1280x720 DVDRip H.264 HDR Ma444-10p DD5.1",
            "720p",
            "DVDRip",
            "AVC",
            "HDR",
            "10bit",
            "AC3",
        ),
        (
            "Show 576p BDRip x264 TrueHD",
            "576p",
            "BDRip",
            "AVC",
            "",
            "",
            "TrueHD",
        ),
        (
            "Show 480p WEB.DL x265 DDP.5.1.Atmos",
            "480p",
            "WEB-DL",
            "HEVC",
            "",
            "",
            "DDP Atmos",
        ),
        ("Show 1080p DTS AC-3", "1080p", "", "", "", "", "DTS"),
        ("Show 1080p AC-3", "1080p", "", "", "", "", "AC3"),
        ("Show 1080p 2AAC", "1080p", "", "", "", "", "AAC"),
    ];
    for (input, res, src, vcodec, hdr, depth, audio) in cases {
        let s = parse_specs_from_text(input, false);
        assert_eq!(s.resolution, res, "resolution mismatch for {input}");
        assert_eq!(s.source, src, "source mismatch for {input}");
        assert_eq!(s.video_codec, vcodec, "video_codec mismatch for {input}");
        assert_eq!(s.hdr_range, hdr, "hdr_range mismatch for {input}");
        assert_eq!(s.bit_depth, depth, "bit_depth mismatch for {input}");
        assert_eq!(s.audio_codec, audio, "audio_codec mismatch for {input}");
    }

    assert_eq!(
        parse_specs_from_text("HDR HLG HDR10 HDR10Plus Dolby Vision", false).hdr_range,
        "DoVi"
    );
    assert_eq!(
        parse_specs_from_text("HDR HLG HDR10 HDR10+", false).hdr_range,
        "HDR10+"
    );
    assert_eq!(
        parse_specs_from_text("HDR HLG HDR10", false).hdr_range,
        "HDR10"
    );
    assert_eq!(parse_specs_from_text("HDR HLG", false).hdr_range, "HLG");
    assert_eq!(
        parse_specs_from_text("UHD BluRay BD-Remux", false).source,
        "REMUX"
    );
}

#[test]
fn test_parse_media_specs_folder_fallback_and_release_group_edge_cases() {
    assert!(parse_media_specs("").is_empty());
    assert!(parse_media_specs("///").is_empty());

    // Direct parent fallback fills missing fields without overriding filename specs or leaking group.
    let parent_fb =
        parse_media_specs("Show.2024.2160p.WEB-DL.HEVC.AAC-ParentGroup/Episode.1080p.mkv");
    assert_eq!(parent_fb.resolution, "1080p");
    assert_eq!(parent_fb.source, "WEB-DL");
    assert_eq!(parent_fb.video_codec, "HEVC");
    assert_eq!(parent_fb.audio_codec, "AAC");
    assert_eq!(parent_fb.release_group, "");

    // Year-only parent folder does not walk up to grandparent.
    let year_parent = parse_media_specs("Show [1080p WEB-DL]/2024/S01E01.strm");
    assert!(year_parent.is_empty());

    // Leading non-group bracket falls through to tail extraction.
    let leading_non_group = parse_media_specs("[1080p] Show.2024.WEB-DL.HEVC-WiKi.mkv");
    assert_eq!(leading_non_group.resolution, "1080p");
    assert_eq!(leading_non_group.release_group, "WiKi");

    // Trailing @Group fallback, whitespace -Group, revision tags, and audio channel fractions.
    assert_eq!(
        parse_media_specs("Show.S01E01@MyGroup[10.5GB].mkv").release_group,
        "MyGroup"
    );
    assert_eq!(parse_media_specs("Show.S01E01@HEVC.mkv").release_group, "");
    assert_eq!(
        parse_media_specs("Show 1080p -WiKi.mkv").release_group,
        "WiKi"
    );
    assert_eq!(
        parse_media_specs("Show 1080p.MyGroup.REPACK.FIXED.END.FIN.mkv").release_group,
        "MyGroup"
    );
    assert_eq!(
        parse_media_specs("Show.1080p.AAC2.0-MyGroup.mkv").release_group,
        "MyGroup"
    );

    // is_non_group_token boundary conditions.
    assert!(is_non_group_token(""));
    assert!(is_non_group_token("2024"));
    assert!(is_non_group_token(&"a".repeat(49)));
    assert!(is_non_group_token("S01E01"));
    assert!(is_non_group_token("tmdbid=12345"));
    assert!(is_non_group_token("全集"));
    assert!(!is_non_group_token("VCB-Studio"));

    // Non-char-boundary and out-of-bounds anchor offsets never panic.
    let cjk_stem = "葬送的芙莉莲.WiKi";
    assert_eq!(
        release_group::extract_release_group_from_stem_with_anchor(cjk_stem, Some(1)),
        ""
    );
    assert_eq!(
        release_group::extract_release_group_from_stem_with_anchor(cjk_stem, Some(999)),
        ""
    );
    assert_eq!(
        release_group::extract_release_group_from_stem_with_anchor("   ", None),
        ""
    );
}

#[test]
fn test_media_parsing_unicode_boundaries_combining_chars_and_multi_edition_tags() {
    // Whitespace-only paths return empty tuples without keeping blank filenames.
    assert_eq!(
        parse_media_title_and_episode("   "),
        (String::new(), String::new(), String::new())
    );
    assert_eq!(
        parse_media_title_and_episode(" /   / \\  "),
        (String::new(), String::new(), String::new())
    );

    // Single-letter "S" folder must not be misclassified as a season folder.
    assert!(!path::is_season_folder("S"));
    assert!(!path::is_season_folder("  S  "));
    assert!(path::is_season_folder("  Season 2  "));
    let (title, ep, _) = parse_media_title_and_episode("Movies/S/S01E02.1080p.mkv");
    assert_eq!(title, "S");
    assert_eq!(ep, "S01E02 · 1080p");

    // CJK-adjacent HDR/DoVi tags and HDR10+ boundaries without false positives.
    let cjk_hdr = parse_media_specs("葬送的芙莉莲HDR10+中字.2160p.mkv");
    assert_eq!(cjk_hdr.hdr_range, "HDR10+");
    assert_eq!(cjk_hdr.resolution, "2160p");

    let cjk_dovi = parse_media_specs("中文DoVi特效.2160p.HEVC-WiKi.mkv");
    assert_eq!(cjk_dovi.hdr_range, "DoVi");
    assert_eq!(cjk_dovi.release_group, "WiKi");

    let embedded_hdr = parse_specs_from_text("Show.XHDR10+Y.DVDRip.mkv", false);
    assert_eq!(embedded_hdr.hdr_range, "");
    assert_eq!(embedded_hdr.source, "DVDRip");

    // Long CJK joint release group (>48 UTF-8 bytes, <=48 chars) stays valid.
    let long_cjk_group = "漫猫字幕社&猫恋汉化组&极影字幕社联合";
    assert!(long_cjk_group.len() > 48);
    assert!(long_cjk_group.chars().count() <= 48);
    assert!(!is_non_group_token(long_cjk_group));
    let cjk_joint = parse_media_specs(&format!(
        "[{long_cjk_group}] 葬送的芙莉莲 - 01 [1080p][HEVC].mkv"
    ));
    assert_eq!(cjk_joint.release_group, long_cjk_group);

    // Multi-edition tags without a group do not masquerade as release groups,
    // while Edition-Group splits cleanly.
    for edition in [
        "IMAX",
        "Remastered",
        "Extended",
        "Unrated",
        "Hybrid",
        "Theatrical",
        "v4",
        "v5",
        "FIXED",
        "RERIP",
        "INTERNAL",
    ] {
        let no_group = parse_media_specs(&format!("Movie.2024.2160p.BluRay.{edition}.mkv"));
        assert_eq!(
            no_group.release_group, "",
            "edition tag {edition} must not be treated as release group"
        );
        let with_group = parse_media_specs(&format!("Movie.2024.2160p.BluRay.{edition}-WiKi.mkv"));
        assert_eq!(with_group.release_group, "WiKi");
    }

    // Trailing CJK bracket annotations are stripped before group extraction.
    let trailing_cjk_bracket = parse_media_specs("Movie.2024.1080p.HEVC-WiKi【10.5GB】.mkv");
    assert_eq!(trailing_cjk_bracket.release_group, "WiKi");

    // Combining marks, punctuation-only Unicode, control chars, and S20E01 are rejected.
    for bad_group in [
        "Show.1080p.——.mkv",
        "Show.1080p.…….mkv",
        "Show.1080p.\u{0301}\u{0302}.mkv",
        "Show.1080p.Wi\x07Ki.mkv",
        "Show.1080p.S20E01.mkv",
    ] {
        let parsed = parse_media_specs(bad_group);
        assert_eq!(
            parsed.release_group, "",
            "invalid candidate in {bad_group:?} must be rejected"
        );
    }

    // Combining characters attached to real letters never panic on UTF-8 boundaries.
    let combining_title =
        parse_media_specs("Cafe\u{0301}.2024.1080p.WEB-DL.HEVC-TeamE\u{0301}.mkv");
    assert_eq!(combining_title.resolution, "1080p");
    assert_eq!(combining_title.release_group, "TeamE\u{0301}");
}
