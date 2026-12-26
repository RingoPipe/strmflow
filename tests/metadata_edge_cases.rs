use md5::{Digest, Md5};
use std::collections::HashSet;
use strmflow::metadata::{
    compute_file_md5, compute_file_md5_async, evaluate_alive_metadata,
    evaluate_cloud_alive_metadata, extract_shared_episode_or_base_prefix, is_paired_to_stem,
    is_stream_tech_cache, is_subtitle_file, parse_nfo_file, parse_nfo_str,
    smart_delete_local_folder_subtree, AliveMetaDecision, AliveMetaInput, CloudAliveMetaInput,
    ParsedNfoMetadata,
};
use strmflow::models::{
    CloudLinkType, MetaConflictPolicy, MetaDownloadSource, MetaLocalOnlyPolicy, StrmMode, SyncTask,
};
use tempfile::tempdir;

fn sample_task(
    conflict_policy: MetaConflictPolicy,
    local_only_policy: MetaLocalOnlyPolicy,
) -> SyncTask {
    SyncTask {
        id: "meta-edge-task".into(),
        name: "MetaEdge".into(),
        enabled: true,
        drive_id: "drv-edge".into(),
        cloud_monitor_path: "/Media".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: String::new(),
        strm_output_dir: String::new(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 0,
        num_threads: 0,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Local,
        cloud_link_type: CloudLinkType::Alist,
        cloud_base_url: String::new(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo,.jpg".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy,
        local_only_policy,
        upload_meta_whitelist: ".nfo".into(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: true,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: false,
        max_delete_count: 50,
        max_delete_ratio: 0.3,
        last_run_at: None,
        last_status: String::new(),
    }
}

#[test]
fn nfo_parse_str_handles_uniqueid_precedence_entities_cdata_and_year_boundaries() {
    let xml = r#"
        <tvshow>
            <uniqueid type="imdb">tt1234567</uniqueid>
            <UNIQUEID default="true" TYPE='tmdb'> 9527 </UNIQUEID>
            <tmdbid>1111</tmdbid>
            <TITLE><![CDATA[ Rock &amp; Roll &lt;Live&gt; &quot;2024&quot; &apos;A&#39; ]]></TITLE>
            <originaltitle>Original &amp; Cut</originaltitle>
            <year>2024-05-01</year>
            <status> Continuing </status>
            <PLOT>Line one
Line two &gt; three</PLOT>
            <seasonnumber>0</seasonnumber>
        </tvshow>
    "#;

    let parsed = parse_nfo_str(xml);
    assert_eq!(
        parsed,
        ParsedNfoMetadata {
            tmdb_id: Some(9527),
            title: "Rock & Roll <Live> \"2024\" 'A'".into(),
            original_title: "Original & Cut".into(),
            year: Some(2024),
            status: "Continuing".into(),
            plot: "Line one\nLine two > three".into(),
            genres: Vec::new(),
            season_number: Some(0),
        }
    );

    // Fallback to <tmdbid> when only non-tmdb uniqueid exists, and to <premiered> when <year> is invalid.
    let fallback_xml = r#"
        <movie>
            <uniqueid type="imdb">tt9999</uniqueid>
            <tmdbid> 42 </tmdbid>
            <year>unknown</year>
            <premiered>1900-01-01</premiered>
            <title><![CDATA[Unclosed CDATA</title>
            <seasonnumber>-1</seasonnumber>
        </movie>
    "#;
    let fallback = parse_nfo_str(fallback_xml);
    assert_eq!(fallback.tmdb_id, Some(42));
    assert_eq!(fallback.year, Some(1900));
    assert_eq!(fallback.title, "<![CDATA[Unclosed CDATA");
    assert_eq!(fallback.season_number, None);

    // Year and TMDB ID boundary checks: 1899/2101 rejected, 2100 accepted, 0/overflow TMDB rejected.
    assert_eq!(parse_nfo_str("<m><year>1899</year></m>").year, None);
    assert_eq!(parse_nfo_str("<m><year>2100</year></m>").year, Some(2100));
    assert_eq!(parse_nfo_str("<m><year>2101</year></m>").year, None);
    assert_eq!(parse_nfo_str("<m><tmdbid>0</tmdbid></m>").tmdb_id, None);
    assert_eq!(
        parse_nfo_str("<m><tmdbid>99999999999999999999999</tmdbid></m>").tmdb_id,
        None
    );
    assert_eq!(parse_nfo_str(""), ParsedNfoMetadata::default());
}

#[test]
fn nfo_parse_file_handles_missing_invalid_utf8_and_read_cap() {
    let tmp = tempdir().unwrap();

    // Missing file returns None.
    assert_eq!(parse_nfo_file(&tmp.path().join("absent.nfo")), None);

    // Invalid UTF-8 bytes are decoded lossily without failing valid XML fields.
    let lossy_path = tmp.path().join("lossy.nfo");
    let mut raw = Vec::new();
    raw.extend_from_slice(b"<movie><tmdbid>77</tmdbid><title>Hello ");
    raw.extend_from_slice(&[0xff, 0xfe]);
    raw.extend_from_slice(b" World</title><year>2022</year></movie>");
    std::fs::write(&lossy_path, raw).unwrap();
    let parsed_lossy = parse_nfo_file(&lossy_path).expect("parse lossy nfo");
    assert_eq!(parsed_lossy.tmdb_id, Some(77));
    assert_eq!(parsed_lossy.year, Some(2022));
    assert!(parsed_lossy.title.starts_with("Hello "));
    assert!(parsed_lossy.title.ends_with(" World"));

    // Files larger than 256 KiB are capped at 256 KiB so trailing tags past the cap are ignored.
    let huge_path = tmp.path().join("huge.nfo");
    let mut huge = String::from("<movie><title>WithinCap</title>");
    huge.push_str(&" ".repeat(260 * 1024));
    huge.push_str("<tmdbid>88888</tmdbid><year>2025</year></movie>");
    std::fs::write(&huge_path, huge).unwrap();
    let parsed_huge = parse_nfo_file(&huge_path).expect("parse capped nfo");
    assert_eq!(parsed_huge.title, "WithinCap");
    assert_eq!(parsed_huge.tmdb_id, None);
    assert_eq!(parsed_huge.year, None);
}

#[test]
fn matcher_public_helpers_cover_dash_suffixes_tech_cache_subtitles_and_prefixes() {
    // Empty stem, exact stem, and .strm/.STRM candidates must never pair.
    assert!(!is_paired_to_stem("Movie.nfo", ""));
    assert!(!is_paired_to_stem("Movie", "Movie"));
    assert!(!is_paired_to_stem("Movie.strm", "Movie"));
    assert!(!is_paired_to_stem("Movie.STRM", "Movie"));

    // All known dash suffixes and Emby/Jellyfin .bif patterns match case-insensitively.
    for suffix in [
        "-thumb.jpg",
        "-THUMB.JPG",
        "-poster.png",
        "-fanart.jpg",
        "-banner.jpg",
        "-landscape.jpg",
        "-clearlogo.png",
        "-clearart.png",
        "-logo.svg",
        "-disc.png",
        "-backdrop.jpg",
        "-mediainfo.json",
        "-320-10.bif",
        "-320-10.BIF",
    ] {
        let candidate = format!("Movie{suffix}");
        assert!(
            is_paired_to_stem(&candidate, "Movie"),
            "expected {candidate} to pair with Movie"
        );
    }
    assert!(!is_paired_to_stem("Movie-320-10.jpg", "Movie"));
    assert!(!is_paired_to_stem("Movie-director-cut.nfo", "Movie"));

    // Stream technical cache detection.
    for cache in [
        "ep-mediainfo.json",
        "ep.MEDIAINFO.JSON",
        "ep-320-10.bif",
        "ep.BIF",
        "ep.trickplay",
        "ep.TRICKPLAY",
    ] {
        assert!(is_stream_tech_cache(cache), "expected tech cache: {cache}");
    }
    for non_cache in ["mediainfo.json", "ep.json", "ep.nfo", "ep.strm"] {
        assert!(
            !is_stream_tech_cache(non_cache),
            "unexpected tech cache: {non_cache}"
        );
    }

    // Subtitle detection across all supported extensions (lower and upper case).
    for ext in [".ass", ".srt", ".ssa", ".sup", ".sub", ".idx", ".vtt"] {
        assert!(is_subtitle_file(&format!("ep.zh{ext}")));
        assert!(is_subtitle_file(&format!("ep.EN{}", ext.to_uppercase())));
    }
    for non_sub in ["ep.nfo", "ep.jpg", "ep.strm", "srt", ""] {
        assert!(!is_subtitle_file(non_sub));
    }

    // Shared episode and movie multi-version prefix extraction.
    assert_eq!(
        extract_shared_episode_or_base_prefix("Show - S01E01 - 2160p.WEB-DL").as_deref(),
        Some("Show - S01E01")
    );
    assert_eq!(
        extract_shared_episode_or_base_prefix("show.s1e001.1080p").as_deref(),
        Some("show.s1e001")
    );
    assert_eq!(
        extract_shared_episode_or_base_prefix("Show S100E1234 - 4K").as_deref(),
        Some("Show S100E1234")
    );
    assert_eq!(
        extract_shared_episode_or_base_prefix("Movie Name (2024) - 2160p Bluray").as_deref(),
        Some("Movie Name (2024)")
    );
    assert_eq!(extract_shared_episode_or_base_prefix("S01E01"), None);
    assert_eq!(extract_shared_episode_or_base_prefix(" - 2160p"), None);
    assert_eq!(
        extract_shared_episode_or_base_prefix("Inception (2010)"),
        None
    );
    assert_eq!(extract_shared_episode_or_base_prefix(""), None);
}

#[test]
fn smart_delete_local_folder_subtree_enforces_safety_and_show_root_cascade() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().join("root");
    let outside = tmp.path().join("outside");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let exts: HashSet<String> = [".nfo", ".jpg"].into_iter().map(String::from).collect();

    // Non-existent target and outside-root target are no-ops.
    let missing_res =
        smart_delete_local_folder_subtree(&root, &root.join("missing"), &exts, false, true, false)
            .unwrap();
    assert!(!missing_res.used_direct_fastpath);
    assert_eq!(missing_res.deleted_strm_count, 0);

    std::fs::write(outside.join("E01.strm"), b"u").unwrap();
    let outside_res =
        smart_delete_local_folder_subtree(&root, &outside, &exts, false, true, false).unwrap();
    assert!(!outside_res.used_direct_fastpath);
    assert!(outside.join("E01.strm").exists());

    // Target equal to strm_root never uses fastpath and never removes strm_root itself.
    let nested = root.join("RootOnlySub");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(nested.join("E01.strm"), b"u").unwrap();
    std::fs::write(nested.join("E01.nfo"), b"n").unwrap();
    let root_res =
        smart_delete_local_folder_subtree(&root, &root, &exts, false, true, false).unwrap();
    assert!(!root_res.used_direct_fastpath);
    assert_eq!(root_res.deleted_strm_count, 1);
    assert_eq!(root_res.deleted_meta_count, 1);
    assert!(root.exists());
    assert!(!nested.exists());

    // Public subdirs, public files, and tech cache count as managed even outside managed_meta_exts.
    let show = root.join("FastShow");
    let s1 = show.join("Season 1");
    let extrafanart = s1.join("extrafanart");
    std::fs::create_dir_all(&extrafanart).unwrap();
    std::fs::write(show.join("tvshow.nfo"), b"<tvshow/>").unwrap();
    std::fs::write(s1.join("E01.strm"), b"u").unwrap();
    std::fs::write(s1.join("theme.mp3"), b"audio").unwrap();
    std::fs::write(s1.join("E01-320-10.bif"), b"bif").unwrap();
    std::fs::write(extrafanart.join("raw.dat"), b"extra").unwrap();

    // Dry-run fastpath reports counts without deleting anything.
    let dry_res = smart_delete_local_folder_subtree(&root, &s1, &exts, false, true, true).unwrap();
    assert!(dry_res.used_direct_fastpath);
    assert_eq!(dry_res.deleted_strm_count, 1);
    assert_eq!(dry_res.deleted_meta_count, 3);
    assert!(s1.exists());

    // Real fastpath on last season cascades Tier 5 cleanup to show_root.
    let real_res =
        smart_delete_local_folder_subtree(&root, &s1, &exts, false, true, false).unwrap();
    assert!(real_res.used_direct_fastpath);
    assert_eq!(real_res.deleted_strm_count, 1);
    assert!(real_res.deleted_meta_count >= 4);
    assert!(!s1.exists());
    assert!(!show.exists());

    // Disabling allow_fastpath uses selective sweep and spares unmanaged local files.
    let mixed = root.join("MixedShow");
    std::fs::create_dir_all(&mixed).unwrap();
    std::fs::write(mixed.join("E01.strm"), b"u").unwrap();
    std::fs::write(mixed.join("E01.nfo"), b"n").unwrap();
    std::fs::write(mixed.join("local.mkv"), b"video").unwrap();
    let selective_res =
        smart_delete_local_folder_subtree(&root, &mixed, &exts, false, false, false).unwrap();
    assert!(!selective_res.used_direct_fastpath);
    assert_eq!(selective_res.deleted_strm_count, 1);
    assert_eq!(selective_res.deleted_meta_count, 1);
    assert_eq!(selective_res.spared_unmanaged_count, 1);
    assert!(!mixed.join("E01.strm").exists());
    assert!(!mixed.join("E01.nfo").exists());
    assert!(mixed.join("local.mkv").exists());
}

#[tokio::test]
async fn sync_md5_and_truth_table_local_only_and_reconcile_edge_cases() {
    let tmp = tempdir().unwrap();

    // Missing file returns Err in both sync and async MD5 helpers.
    let missing = tmp.path().join("missing.bin");
    assert!(compute_file_md5(&missing).is_err());
    assert!(compute_file_md5_async(missing).await.is_err());

    // Exact 64 KiB and 64 KiB + 1 byte buffer boundary digests.
    for size in [64 * 1024usize, 64 * 1024 + 1] {
        let p = tmp.path().join(format!("chunk_{size}.bin"));
        let data: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
        std::fs::write(&p, &data).unwrap();
        let expected = format!("{:x}", Md5::digest(&data));
        assert_eq!(compute_file_md5(&p).unwrap(), expected);
        assert_eq!(compute_file_md5_async(p).await.unwrap(), expected);
    }

    // State 1 (cloud=false, local=false) is always NoOp.
    let task_del = sample_task(
        MetaConflictPolicy::CloudOverwrite,
        MetaLocalOnlyPolicy::DeleteLocal,
    );
    assert_eq!(
        evaluate_alive_metadata(
            &task_del,
            AliveMetaInput {
                cloud_exists: false,
                local_exists: false,
                same_content: false,
                cloud_mtime: 0,
                local_mtime: 0,
                cloud_explicitly_deleted_event: true,
                allowed_for_upload: true,
            },
        ),
        AliveMetaDecision::NoOp
    );

    // State 5 (cloud=false, local=true) across all four MetaLocalOnlyPolicy variants.
    let local_only_cases = [
        (
            MetaLocalOnlyPolicy::DeleteLocal,
            false,
            true,
            AliveMetaDecision::DeleteLocal,
        ),
        (
            MetaLocalOnlyPolicy::KeepLocal,
            true,
            true,
            AliveMetaDecision::NoOp,
        ),
        (
            MetaLocalOnlyPolicy::KeepUnlessCloudDeleted,
            false,
            true,
            AliveMetaDecision::NoOp,
        ),
        (
            MetaLocalOnlyPolicy::KeepUnlessCloudDeleted,
            true,
            true,
            AliveMetaDecision::DeleteLocal,
        ),
        (
            MetaLocalOnlyPolicy::UploadToCloud,
            true,
            true,
            AliveMetaDecision::DeleteLocal,
        ),
        (
            MetaLocalOnlyPolicy::UploadToCloud,
            false,
            true,
            AliveMetaDecision::UploadNewToCloud,
        ),
        (
            MetaLocalOnlyPolicy::UploadToCloud,
            false,
            false,
            AliveMetaDecision::NoOp,
        ),
    ];
    for (policy, deleted_event, allow_upload, expected) in local_only_cases {
        let task = sample_task(MetaConflictPolicy::KeepLocal, policy);
        assert_eq!(
            evaluate_alive_metadata(
                &task,
                AliveMetaInput {
                    cloud_exists: false,
                    local_exists: true,
                    same_content: false,
                    cloud_mtime: 0,
                    local_mtime: 100,
                    cloud_explicitly_deleted_event: deleted_event,
                    allowed_for_upload: allow_upload,
                },
            ),
            expected,
            "mismatch for local_only_policy={policy:?}, deleted_event={deleted_event}, allow_upload={allow_upload}"
        );
    }

    // Reconcile edge cases: negative cloud_size with empty MD5 and unreadable directory path.
    let file = tmp.path().join("item.nfo");
    std::fs::write(&file, b"<movie/>").unwrap();
    assert_eq!(
        evaluate_cloud_alive_metadata(
            &task_del,
            CloudAliveMetaInput {
                local_path: &file,
                cloud_size: -1,
                cloud_md5: "",
                cloud_mtime: 100,
                allowed_for_upload: false,
            },
        ),
        AliveMetaDecision::OverwriteLocalFromCloud
    );

    let dir_as_file = tmp.path().join("dir_entry");
    std::fs::create_dir_all(&dir_as_file).unwrap();
    assert_eq!(
        evaluate_cloud_alive_metadata(
            &task_del,
            CloudAliveMetaInput {
                local_path: &dir_as_file,
                cloud_size: -1,
                cloud_md5: "d41d8cd98f00b204e9800998ecf8427e",
                cloud_mtime: 100,
                allowed_for_upload: false,
            },
        ),
        AliveMetaDecision::OverwriteLocalFromCloud
    );
}

#[test]
fn nfo_parse_str_prevents_double_unescape_and_bounds_size_and_genres() {
    // Double-escaped entity `&amp;lt;` must decode to literal `&lt;`, not `<`.
    let xml = "<movie><title>A &amp;lt;script&amp;gt; &amp;amp; B</title></movie>";
    let parsed = parse_nfo_str(xml);
    assert_eq!(parsed.title, "A &lt;script&gt; &amp; B");

    // Direct parse_nfo_str enforces the 256 KiB cap on a valid UTF-8 boundary (including multi-byte chars).
    let mut huge = String::from("<movie><title>WithinCap</title>");
    huge.push_str(&"中".repeat(90 * 1024));
    huge.push_str("<tmdbid>99999</tmdbid></movie>");
    let parsed_huge = parse_nfo_str(&huge);
    assert_eq!(parsed_huge.title, "WithinCap");
    assert_eq!(parsed_huge.tmdb_id, None);

    // Genre extraction is capped at 64 unique entries.
    let mut many_genres = String::from("<movie>");
    for i in 0..100 {
        many_genres.push_str(&format!("<genre>Genre{i}</genre>"));
    }
    many_genres.push_str("</movie>");
    let parsed_genres = parse_nfo_str(&many_genres);
    assert_eq!(parsed_genres.genres.len(), 64);
    assert_eq!(parsed_genres.genres[0], "Genre0");
    assert_eq!(parsed_genres.genres[63], "Genre63");
}

#[test]
fn smart_delete_rejects_parent_dir_traversal() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().join("root");
    let outside = tmp.path().join("outside");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let victim = outside.join("keep.nfo");
    std::fs::write(&victim, b"<movie/>").unwrap();

    let traversal_target = root.join("..").join("outside");
    let managed: HashSet<String> = [".nfo".to_string()].into_iter().collect();
    let res =
        smart_delete_local_folder_subtree(&root, &traversal_target, &managed, true, true, false)
            .unwrap();
    assert!(!res.used_direct_fastpath);
    assert_eq!(res.deleted_meta_count, 0);
    assert!(victim.exists());
}

#[cfg(unix)]
#[test]
fn smart_delete_and_gc_never_follow_symlinks_into_external_dirs() {
    use std::os::unix::fs::symlink;
    use strmflow::metadata::gc_after_strm_deleted;

    let tmp = tempdir().unwrap();
    let root = tmp.path().join("strm_root");
    let external = tmp.path().join("external_important");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&external).unwrap();
    let external_file = external.join("precious.mkv");
    std::fs::write(&external_file, b"important").unwrap();

    // Symlink target_folder must be ignored completely by smart_delete.
    let link_target = root.join("LinkedShow");
    symlink(&external, &link_target).unwrap();
    let managed: HashSet<String> = [".nfo".to_string()].into_iter().collect();
    let res = smart_delete_local_folder_subtree(&root, &link_target, &managed, true, true, false)
        .unwrap();
    assert!(!res.used_direct_fastpath);
    assert!(external_file.exists());
    assert!(std::fs::symlink_metadata(&link_target).is_ok());

    // A folder containing a symlink child must not take the direct remove_dir_all fastpath.
    let show_with_link = root.join("ShowWithLink");
    std::fs::create_dir_all(&show_with_link).unwrap();
    std::fs::write(show_with_link.join("ep1.strm"), b"http://example/ep1").unwrap();
    symlink(&external, show_with_link.join("extrafanart")).unwrap();
    let res_child =
        smart_delete_local_folder_subtree(&root, &show_with_link, &managed, true, true, false)
            .unwrap();
    assert!(!res_child.used_direct_fastpath);
    assert_eq!(res_child.spared_unmanaged_count, 1);
    assert!(external_file.exists());

    // GC removing symlinked paired/public assets pointing to an external dir must unlink
    // the symlinks via `remove_path` without recursing into the external target.
    let gc_show = root.join("GcShow");
    std::fs::create_dir_all(&gc_show).unwrap();
    let strm = gc_show.join("Movie.strm");
    let nfo_link = gc_show.join("Movie.nfo");
    let poster_link = gc_show.join("poster.jpg");
    symlink(&external, &nfo_link).unwrap();
    symlink(&external, &poster_link).unwrap();
    let removed = gc_after_strm_deleted(&root, &strm, true, false, false).unwrap();
    assert!(removed.contains(&nfo_link));
    assert!(removed.contains(&poster_link));
    assert!(std::fs::symlink_metadata(&nfo_link).is_err());
    assert!(std::fs::symlink_metadata(&poster_link).is_err());
    assert!(external_file.exists());
}

#[cfg(unix)]
#[test]
fn smart_delete_disables_fastpath_on_walk_error() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempdir().unwrap();
    let root = tmp.path().join("strm_root");
    let target = root.join("ShowWithLockedSubdir");
    let locked_dir = target.join("locked");
    std::fs::create_dir_all(&locked_dir).unwrap();
    let strm = target.join("ep1.strm");
    let precious = locked_dir.join("precious.mkv");
    std::fs::write(&strm, b"http://example/ep1").unwrap();
    std::fs::write(&precious, b"unmanaged").unwrap();

    std::fs::set_permissions(&locked_dir, std::fs::Permissions::from_mode(0o000)).unwrap();
    let unreadable = std::fs::read_dir(&locked_dir).is_err();
    if !unreadable {
        std::fs::set_permissions(&locked_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }

    let managed: HashSet<String> = [".nfo".to_string()].into_iter().collect();
    let res = smart_delete_local_folder_subtree(&root, &target, &managed, true, true, false);
    std::fs::set_permissions(&locked_dir, std::fs::Permissions::from_mode(0o755)).unwrap();

    let res = res.unwrap();
    assert!(!res.used_direct_fastpath);
    assert!(!strm.exists());
    assert!(precious.exists());
}
