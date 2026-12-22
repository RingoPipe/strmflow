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
