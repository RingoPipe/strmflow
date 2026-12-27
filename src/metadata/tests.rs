use super::gc::parse_season_number;
use super::matcher::{
    has_surviving_main_strm_excluding, has_surviving_main_strm_excluding_set,
    matches_any_paired_stem,
};
use super::*;
use md5::{Digest, Md5};
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use tempfile::tempdir;

#[test]
fn test_strict_stem_boundary_prevents_e010_and_sequel_false_positives() {
    assert!(is_paired_to_stem(
        "凡人 S01E01 - 1080p.nfo",
        "凡人 S01E01 - 1080p"
    ));
    assert!(is_paired_to_stem(
        "凡人 S01E01 - 1080p.zh-CN.ass",
        "凡人 S01E01 - 1080p"
    ));
    assert!(is_paired_to_stem(
        "凡人 S01E01 - 1080p-thumb.jpg",
        "凡人 S01E01 - 1080p"
    ));
    assert!(is_paired_to_stem(
        "凡人 S01E01 - 1080p-mediainfo.json",
        "凡人 S01E01 - 1080p"
    ));
    // Must not match E010 when stem is E01, or Iron Man 2 when stem is Iron Man.
    assert!(!is_paired_to_stem("凡人 S01E010.nfo", "凡人 S01E01"));
    assert!(!is_paired_to_stem("钢铁侠2.nfo", "钢铁侠"));
    // Must not match 2160p when stem is 1080p.
    assert!(!is_paired_to_stem(
        "凡人 S01E01 - 2160p.nfo",
        "凡人 S01E01 - 1080p"
    ));
}

#[test]
fn test_five_tier_multi_version_and_show_root_cascade_gc() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let show = root.join("孤独摇滚");
    let s1 = show.join("Season 1");
    std::fs::create_dir_all(&s1).unwrap();

    // Show & Season public metadata
    std::fs::write(show.join("tvshow.nfo"), b"<tvshow/>").unwrap();
    std::fs::write(show.join("poster.jpg"), b"img").unwrap();
    std::fs::write(show.join("season01-poster.jpg"), b"s1img").unwrap();
    std::fs::write(s1.join("season.nfo"), b"<season/>").unwrap();
    std::fs::write(s1.join("poster.jpg"), b"s1p").unwrap();

    // Multi-version S01E01: 1080p + 2160p + shared S01E01-thumb.jpg
    let v1080 = s1.join("孤独摇滚 - S01E01 - 1080p.strm");
    let v2160 = s1.join("孤独摇滚 - S01E01 - 2160p.strm");
    std::fs::write(&v1080, b"url1").unwrap();
    std::fs::write(&v2160, b"url2").unwrap();
    std::fs::write(s1.join("孤独摇滚 - S01E01 - 1080p.nfo"), b"n1").unwrap();
    std::fs::write(s1.join("孤独摇滚 - S01E01 - 1080p-mediainfo.json"), b"m1").unwrap();
    std::fs::write(s1.join("孤独摇滚 - S01E01 - 2160p.nfo"), b"n2").unwrap();
    std::fs::write(s1.join("孤独摇滚 - S01E01-thumb.jpg"), b"shared").unwrap();

    // Delete only 1080p: 1080p paired files removed; 2160p, shared thumb, and season/show kept.
    std::fs::remove_file(&v1080).unwrap();
    gc_after_strm_deleted(root, &v1080, false, true, false).unwrap();
    assert!(!s1.join("孤独摇滚 - S01E01 - 1080p.nfo").exists());
    assert!(!s1.join("孤独摇滚 - S01E01 - 1080p-mediainfo.json").exists());
    assert!(s1.join("孤独摇滚 - S01E01 - 2160p.nfo").exists());
    assert!(s1.join("孤独摇滚 - S01E01-thumb.jpg").exists());
    assert!(s1.join("season.nfo").exists());
    assert!(show.join("tvshow.nfo").exists());

    // Delete remaining 2160p: all 5 tiers cascade, removing Season 1 and show root.
    std::fs::remove_file(&v2160).unwrap();
    gc_after_strm_deleted(root, &v2160, false, true, false).unwrap();
    assert!(!s1.exists());
    assert!(!show.exists());
}

#[test]
fn test_smart_whole_folder_fastpath_vs_protected_file_fallback() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let exts: HashSet<String> = [".nfo", ".jpg", ".ass"]
        .into_iter()
        .map(String::from)
        .collect();

    // Pure STRM + metadata folder uses direct `remove_dir_all` fast path.
    let show_a = root.join("ShowA");
    std::fs::create_dir_all(show_a.join("Season 1")).unwrap();
    std::fs::write(show_a.join("tvshow.nfo"), b"x").unwrap();
    std::fs::write(show_a.join("Season 1/E01.strm"), b"u").unwrap();
    std::fs::write(show_a.join("Season 1/E01.nfo"), b"n").unwrap();

    let r1 = smart_delete_local_folder_subtree(root, &show_a, &exts, false, true, false).unwrap();
    assert!(r1.used_direct_fastpath);
    assert_eq!(r1.deleted_strm_count, 1);
    assert!(!show_a.exists());

    // Folder containing protected `.ass` subtitle falls back to selective sweep.
    let show_b = root.join("ShowB");
    std::fs::create_dir_all(&show_b).unwrap();
    std::fs::write(show_b.join("E01.strm"), b"u").unwrap();
    std::fs::write(show_b.join("E01.nfo"), b"n").unwrap();
    std::fs::write(show_b.join("E01.ass"), b"hand-timed-sub").unwrap();

    let r2 = smart_delete_local_folder_subtree(root, &show_b, &exts, true, true, false).unwrap();
    assert!(!r2.used_direct_fastpath);
    assert!(!show_b.join("E01.strm").exists());
    assert!(!show_b.join("E01.nfo").exists());
    assert!(show_b.join("E01.ass").exists());
}

#[test]
fn test_compute_file_md5_streaming_matches_in_memory_digest() {
    let tmp = tempdir().unwrap();

    // Empty file
    let empty = tmp.path().join("empty.bin");
    std::fs::write(&empty, b"").unwrap();
    assert_eq!(
        compute_file_md5(&empty).unwrap(),
        "d41d8cd98f00b204e9800998ecf8427e"
    );

    // Small file
    let small = tmp.path().join("small.txt");
    std::fs::write(&small, b"hello world").unwrap();
    assert_eq!(
        compute_file_md5(&small).unwrap(),
        "5eb63bbbe01eeed093cb22bb8f5acdc3"
    );

    // Multi-chunk file (> 64 KiB buffer)
    let large = tmp.path().join("large.bin");
    let payload: Vec<u8> = (0..(200 * 1024)).map(|i| (i % 251) as u8).collect();
    std::fs::write(&large, &payload).unwrap();
    let expected = format!("{:x}", Md5::digest(&payload));
    assert_eq!(compute_file_md5(&large).unwrap(), expected);
}

#[test]
fn test_has_surviving_main_strm_ignores_auxiliary_dirs_and_gc_uses_it() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();

    assert!(!has_surviving_main_strm(&root.join("nonexistent")));
    assert!(!has_surviving_main_strm(root));

    // Auxiliary directories (trailers/extras/sample) must be ignored
    std::fs::create_dir_all(root.join("Show/trailers")).unwrap();
    std::fs::create_dir_all(root.join("Show/extras")).unwrap();
    std::fs::create_dir_all(root.join("Show/sample")).unwrap();
    std::fs::write(root.join("Show/trailers/t1.strm"), b"u").unwrap();
    std::fs::write(root.join("Show/extras/e1.strm"), b"u").unwrap();
    std::fs::write(root.join("Show/sample/s1.strm"), b"u").unwrap();
    assert!(!has_surviving_main_strm(&root.join("Show")));

    // Real main STRM triggers immediate true
    let s1 = root.join("Show/Season 1");
    std::fs::create_dir_all(&s1).unwrap();
    let ep1 = s1.join("E01.strm");
    std::fs::write(&ep1, b"u").unwrap();
    assert!(has_surviving_main_strm(&root.join("Show")));
    assert!(!has_surviving_main_strm_excluding(
        &root.join("Show"),
        Some(&ep1)
    ));

    // Verify gc_after_strm_deleted uses has_surviving_main_strm (0 count_surviving_main_strms calls)
    test_reset_count_surviving_calls_for_dir(&s1);
    test_reset_count_surviving_calls_for_dir(&root.join("Show"));
    std::fs::write(s1.join("season.nfo"), b"<season/>").unwrap();
    // Dry-run still sees folder would become empty without deleting files
    let dry_removed = gc_after_strm_deleted(root, &ep1, false, true, true).unwrap();
    assert!(dry_removed.iter().any(|p| p.ends_with("season.nfo")));
    assert!(s1.join("season.nfo").exists());
    assert_eq!(test_count_surviving_calls_for_dir(&s1), 0);
    assert_eq!(test_count_surviving_calls_for_dir(&root.join("Show")), 0);
}

#[test]
fn test_batch_gc_200_strms_matches_sequential_and_scans_dir_once() {
    fn populate_season(root: &Path, include_surviving_ep: bool) -> (PathBuf, Vec<PathBuf>) {
        let show = root.join("BigShow");
        let s1 = show.join("Season 1");
        std::fs::create_dir_all(&s1).unwrap();
        std::fs::write(show.join("tvshow.nfo"), b"<tvshow/>").unwrap();
        std::fs::write(show.join("poster.jpg"), b"show-poster").unwrap();
        std::fs::write(show.join("season01-poster.jpg"), b"s1-poster").unwrap();
        std::fs::write(s1.join("season.nfo"), b"<season/>").unwrap();
        std::fs::write(s1.join("poster.jpg"), b"s1-local").unwrap();

        let mut strm_paths = Vec::with_capacity(200);
        for i in 1..=200 {
            let stem = format!("BigShow - S01E{:03} - 1080p", i);
            let sp = s1.join(format!("{}.strm", stem));
            std::fs::write(&sp, b"url").unwrap();
            std::fs::write(s1.join(format!("{}.nfo", stem)), b"nfo").unwrap();
            std::fs::write(s1.join(format!("{}-thumb.jpg", stem)), b"thumb").unwrap();
            std::fs::write(s1.join(format!("{}.zh.ass", stem)), b"sub").unwrap();
            std::fs::write(
                s1.join(format!("BigShow - S01E{:03}-poster.jpg", i)),
                b"shared",
            )
            .unwrap();
            strm_paths.push(sp);
        }
        if include_surviving_ep {
            let keep_stem = "BigShow - S01E201 - 1080p";
            std::fs::write(s1.join(format!("{}.strm", keep_stem)), b"keep").unwrap();
            std::fs::write(s1.join(format!("{}.nfo", keep_stem)), b"keep-nfo").unwrap();
        }
        (s1, strm_paths)
    }

    // Case A: 200 deleted `.strm` files with 1 surviving episode in the same folder
    let seq_tmp = tempdir().unwrap();
    let batch_tmp = tempdir().unwrap();
    let (seq_s1, seq_strms) = populate_season(seq_tmp.path(), true);
    let (batch_s1, batch_strms) = populate_season(batch_tmp.path(), true);

    for sp in &seq_strms {
        std::fs::remove_file(sp).unwrap();
    }
    for sp in &batch_strms {
        std::fs::remove_file(sp).unwrap();
    }

    test_reset_read_dir_calls_for_dir(&seq_s1);
    test_reset_read_dir_calls_for_dir(&batch_s1);

    let mut seq_removed_rel: BTreeSet<PathBuf> = BTreeSet::new();
    for sp in &seq_strms {
        for p in gc_after_strm_deleted(seq_tmp.path(), sp, false, true, false).unwrap() {
            seq_removed_rel.insert(p.strip_prefix(seq_tmp.path()).unwrap().to_path_buf());
        }
    }
    let batch_removed =
        gc_after_strms_deleted_batch(batch_tmp.path(), &batch_strms, false, true, false).unwrap();
    let batch_removed_rel: BTreeSet<PathBuf> = batch_removed
        .iter()
        .map(|p| p.strip_prefix(batch_tmp.path()).unwrap().to_path_buf())
        .collect();

    assert_eq!(batch_removed_rel, seq_removed_rel);
    assert_eq!(batch_removed_rel.len(), 200 * 4);
    assert_eq!(test_read_dir_calls_for_dir(&seq_s1), 200);
    assert_eq!(test_read_dir_calls_for_dir(&batch_s1), 1);
    assert!(batch_s1.join("BigShow - S01E201 - 1080p.nfo").exists());
    assert!(batch_s1.join("season.nfo").exists());

    // Case B: All 200 `.strm` files deleted -> empties Season 1 and cascades to Show Root
    let seq_tmp2 = tempdir().unwrap();
    let batch_tmp2 = tempdir().unwrap();
    let (_seq_s1_2, seq_strms2) = populate_season(seq_tmp2.path(), false);
    let (batch_s1_2, batch_strms2) = populate_season(batch_tmp2.path(), false);

    for sp in &seq_strms2 {
        std::fs::remove_file(sp).unwrap();
    }
    for sp in &batch_strms2 {
        std::fs::remove_file(sp).unwrap();
    }

    test_reset_read_dir_calls_for_dir(&batch_s1_2);
    let mut seq_removed_rel2: BTreeSet<PathBuf> = BTreeSet::new();
    for sp in &seq_strms2 {
        for p in gc_after_strm_deleted(seq_tmp2.path(), sp, false, true, false).unwrap() {
            seq_removed_rel2.insert(p.strip_prefix(seq_tmp2.path()).unwrap().to_path_buf());
        }
    }
    let batch_removed2 =
        gc_after_strms_deleted_batch(batch_tmp2.path(), &batch_strms2, false, true, false).unwrap();
    let batch_removed_rel2: BTreeSet<PathBuf> = batch_removed2
        .iter()
        .map(|p| p.strip_prefix(batch_tmp2.path()).unwrap().to_path_buf())
        .collect();

    assert_eq!(batch_removed_rel2, seq_removed_rel2);
    assert_eq!(test_read_dir_calls_for_dir(&batch_s1_2), 1);
    assert!(!batch_tmp2.path().join("BigShow").exists());
}

#[test]
fn test_gc_after_strm_deleted_regression_multiversion_subtitles_dry_run_and_show_cascade() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let show = root.join("CascadeShow");
    let s1 = show.join("Season 1");
    let s2 = show.join("Season 2");
    std::fs::create_dir_all(&s1).unwrap();
    std::fs::create_dir_all(&s2).unwrap();

    // Show-level and season-level metadata
    std::fs::write(show.join("tvshow.nfo"), b"<tvshow/>").unwrap();
    std::fs::write(show.join("season01-poster.jpg"), b"s1p").unwrap();
    std::fs::write(show.join("season02-poster.jpg"), b"s2p").unwrap();
    std::fs::write(s1.join("season.nfo"), b"<s1/>").unwrap();
    std::fs::write(s2.join("season.nfo"), b"<s2/>").unwrap();

    // Season 1: Multi-version E01 (1080p + 2160p) + protected subtitle + E010 false-positive guard
    let e01_1080 = s1.join("CascadeShow - S01E01 - 1080p.strm");
    let e01_2160 = s1.join("CascadeShow - S01E01 - 2160p.strm");
    std::fs::write(&e01_1080, b"u1").unwrap();
    std::fs::write(&e01_2160, b"u2").unwrap();
    std::fs::write(s1.join("CascadeShow - S01E01 - 1080p.nfo"), b"n1").unwrap();
    std::fs::write(s1.join("CascadeShow - S01E01 - 1080p.zh.ass"), b"sub1").unwrap();
    std::fs::write(s1.join("CascadeShow - S01E01 - 2160p.nfo"), b"n2").unwrap();
    std::fs::write(s1.join("CascadeShow - S01E01-thumb.jpg"), b"shared").unwrap();

    // Season 2: One surviving episode
    let s2_e01 = s2.join("CascadeShow - S02E01.strm");
    std::fs::write(&s2_e01, b"u3").unwrap();
    std::fs::write(s2.join("CascadeShow - S02E01.nfo"), b"n3").unwrap();
    assert!(has_any_surviving_main_strm(&show));

    // dry_run = true on 1080p: reports paired files without deleting anything on disk
    let dry_list = gc_after_strm_deleted(root, &e01_1080, true, true, true).unwrap();
    assert!(dry_list
        .iter()
        .any(|p| p.ends_with("CascadeShow - S01E01 - 1080p.nfo")));
    assert!(!dry_list
        .iter()
        .any(|p| p.ends_with("CascadeShow - S01E01 - 1080p.zh.ass")));
    assert!(!dry_list
        .iter()
        .any(|p| p.ends_with("CascadeShow - S01E01-thumb.jpg")));
    assert!(s1.join("CascadeShow - S01E01 - 1080p.nfo").exists());

    // Delete 1080p with protect_subtitles = true -> subtitle kept, 2160p & shared thumb kept
    std::fs::remove_file(&e01_1080).unwrap();
    gc_after_strm_deleted(root, &e01_1080, true, true, false).unwrap();
    assert!(!s1.join("CascadeShow - S01E01 - 1080p.nfo").exists());
    assert!(s1.join("CascadeShow - S01E01 - 1080p.zh.ass").exists());
    assert!(s1.join("CascadeShow - S01E01 - 2160p.nfo").exists());
    assert!(s1.join("CascadeShow - S01E01-thumb.jpg").exists());

    // Delete 2160p with protect_subtitles = true -> Season 1 empties, shared thumb + season.nfo +
    // season01-poster.jpg removed, protected subtitle preserved (so s1 dir stays), and
    // Show tvshow.nfo and Season 2 stay intact.
    std::fs::remove_file(&e01_2160).unwrap();
    gc_after_strm_deleted(root, &e01_2160, true, true, false).unwrap();
    assert!(!s1.join("CascadeShow - S01E01 - 2160p.nfo").exists());
    assert!(!s1.join("CascadeShow - S01E01-thumb.jpg").exists());
    assert!(!s1.join("season.nfo").exists());
    assert!(!show.join("season01-poster.jpg").exists());
    assert!(s1.join("CascadeShow - S01E01 - 1080p.zh.ass").exists());
    assert!(show.join("tvshow.nfo").exists());
    assert!(show.join("season02-poster.jpg").exists());
    assert!(s2.join("CascadeShow - S02E01.nfo").exists());

    // Delete Season 2 episode -> show_root cascades (tvshow.nfo & season02-poster removed,
    // s2 removed, show stays only because protected subtitle inside s1 remains)
    std::fs::remove_file(&s2_e01).unwrap();
    gc_after_strm_deleted(root, &s2_e01, true, true, false).unwrap();
    assert!(!s2.exists());
    assert!(!show.join("season02-poster.jpg").exists());
    assert!(!show.join("tvshow.nfo").exists());
    assert!(s1.join("CascadeShow - S01E01 - 1080p.zh.ass").exists());
    assert!(!has_any_surviving_main_strm(&show));
}

#[tokio::test]
async fn test_metadata_async_wrappers_match_sync_behavior() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();

    // Verify compute_file_md5_async matches synchronous digest
    let sample = root.join("sample.nfo");
    std::fs::write(&sample, b"<movie><title>Async</title></movie>").unwrap();
    let sync_md5 = compute_file_md5(&sample).unwrap();
    let async_md5 = compute_file_md5_async(sample.clone()).await.unwrap();
    assert_eq!(async_md5, sync_md5);

    // Verify smart_delete_local_folder_subtree_async removes pure STRM subtree
    let show = root.join("ShowAsync");
    std::fs::create_dir_all(show.join("Season 1")).unwrap();
    std::fs::write(show.join("tvshow.nfo"), b"<tvshow/>").unwrap();
    std::fs::write(show.join("Season 1/E01.strm"), b"http://example.com/1").unwrap();
    std::fs::write(show.join("Season 1/E01.nfo"), b"<ep/>").unwrap();
    let exts: HashSet<String> = [".nfo".into(), ".jpg".into()].into_iter().collect();
    let del_res = smart_delete_local_folder_subtree_async(
        root.to_path_buf(),
        show.clone(),
        exts,
        false,
        true,
        false,
    )
    .await
    .unwrap();
    assert!(del_res.used_direct_fastpath);
    assert_eq!(del_res.deleted_strm_count, 1);
    assert!(!show.exists());

    // Verify gc_after_strms_deleted_batch_async removes paired metadata
    let show2 = root.join("ShowGc");
    let s1 = show2.join("Season 1");
    std::fs::create_dir_all(&s1).unwrap();
    let ep = s1.join("ShowGc - S01E01.strm");
    let nfo = s1.join("ShowGc - S01E01.nfo");
    std::fs::write(&ep, b"http://example.com/2").unwrap();
    std::fs::write(&nfo, b"<ep/>").unwrap();
    std::fs::remove_file(&ep).unwrap();

    let removed =
        gc_after_strms_deleted_batch_async(root.to_path_buf(), vec![ep], false, true, false)
            .await
            .unwrap();
    assert!(removed.iter().any(|p| p == &nfo));
    assert!(!nfo.exists());
}

#[test]
fn test_count_surviving_main_strms_up_to_respects_limit_and_ignores_auxiliary_dirs() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();

    assert_eq!(
        count_surviving_main_strms_up_to(&root.join("missing"), Some(5)),
        0
    );

    // Populate auxiliary folders whose .strm files must be skipped.
    std::fs::create_dir_all(root.join("Show/trailers")).unwrap();
    std::fs::create_dir_all(root.join("Show/extras")).unwrap();
    std::fs::create_dir_all(root.join("Show/sample")).unwrap();
    std::fs::write(root.join("Show/trailers/t1.strm"), b"u").unwrap();
    std::fs::write(root.join("Show/extras/e1.strm"), b"u").unwrap();
    std::fs::write(root.join("Show/sample/s1.strm"), b"u").unwrap();

    // Populate 10 main .strm files across two seasons plus non-strm sidecars.
    let s1 = root.join("Show/Season 1");
    let s2 = root.join("Show/Season 2");
    std::fs::create_dir_all(&s1).unwrap();
    std::fs::create_dir_all(&s2).unwrap();
    for i in 1..=5 {
        std::fs::write(s1.join(format!("E{:02}.strm", i)), b"u").unwrap();
        std::fs::write(s1.join(format!("E{:02}.nfo", i)), b"n").unwrap();
        std::fs::write(s2.join(format!("E{:02}.STRM", i)), b"u").unwrap();
    }

    test_reset_count_surviving_calls_for_dir(root);
    assert_eq!(count_surviving_main_strms_up_to(root, Some(0)), 0);
    assert_eq!(count_surviving_main_strms_up_to(root, Some(1)), 1);
    assert_eq!(count_surviving_main_strms_up_to(root, Some(4)), 4);
    assert_eq!(count_surviving_main_strms_up_to(root, Some(10)), 10);
    assert_eq!(count_surviving_main_strms_up_to(root, Some(25)), 10);
    assert_eq!(count_surviving_main_strms_up_to(root, None), 10);
    assert_eq!(count_surviving_main_strms(root), 10);
    // Each call (including count_surviving_main_strms delegation) records exactly once.
    assert_eq!(test_count_surviving_calls_for_dir(root), 7);
}

fn make_metadata_eval_task(policy: crate::models::MetaConflictPolicy) -> crate::models::SyncTask {
    use crate::models::*;
    SyncTask {
        id: "meta-eval-task".into(),
        name: "MetaEval".into(),
        enabled: true,
        drive_id: "drv-1".into(),
        cloud_monitor_path: "/MediaDrive".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: String::new(),
        strm_output_dir: String::new(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: true,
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
        conflict_policy: policy,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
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
fn test_evaluate_cloud_alive_metadata_skips_md5_when_policy_or_size_decides() {
    use crate::models::MetaConflictPolicy;

    let tmp = tempdir().unwrap();
    let local_file = tmp.path().join("movie.nfo");
    let content = b"<movie><title>Local</title></movie>";
    std::fs::write(&local_file, content).unwrap();
    let local_size = content.len() as i64;
    let local_md5 = format!("{:x}", Md5::digest(content));
    let other_md5 = "00000000000000000000000000000000";
    let local_mtime = std::fs::metadata(&local_file)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;

    // KeepLocal never hashes regardless of MD5 or upload permission.
    test_reset_md5_calls_for_path(&local_file);
    let task_keep = make_metadata_eval_task(MetaConflictPolicy::KeepLocal);
    assert_eq!(
        evaluate_cloud_alive_metadata(
            &task_keep,
            CloudAliveMetaInput {
                local_path: &local_file,
                cloud_size: local_size,
                cloud_md5: other_md5,
                cloud_mtime: local_mtime + 100,
                allowed_for_upload: true,
            },
        ),
        AliveMetaDecision::NoOp
    );
    assert_eq!(test_md5_calls_for_path(&local_file), 0);

    // Non-uploadable LocalUpload returns NoOp without hashing.
    let task_local_upload = make_metadata_eval_task(MetaConflictPolicy::LocalUpload);
    assert_eq!(
        evaluate_cloud_alive_metadata(
            &task_local_upload,
            CloudAliveMetaInput {
                local_path: &local_file,
                cloud_size: local_size,
                cloud_md5: other_md5,
                cloud_mtime: local_mtime,
                allowed_for_upload: false,
            },
        ),
        AliveMetaDecision::NoOp
    );
    assert_eq!(test_md5_calls_for_path(&local_file), 0);

    // Equal-mtime NewerWins and non-uploadable local-newer NewerWins return NoOp without hashing.
    let task_newer = make_metadata_eval_task(MetaConflictPolicy::NewerWins);
    assert_eq!(
        evaluate_cloud_alive_metadata(
            &task_newer,
            CloudAliveMetaInput {
                local_path: &local_file,
                cloud_size: local_size,
                cloud_md5: other_md5,
                cloud_mtime: local_mtime,
                allowed_for_upload: true,
            },
        ),
        AliveMetaDecision::NoOp
    );
    assert_eq!(
        evaluate_cloud_alive_metadata(
            &task_newer,
            CloudAliveMetaInput {
                local_path: &local_file,
                cloud_size: local_size,
                cloud_md5: other_md5,
                cloud_mtime: local_mtime - 60,
                allowed_for_upload: false,
            },
        ),
        AliveMetaDecision::NoOp
    );
    assert_eq!(test_md5_calls_for_path(&local_file), 0);

    // Non-negative size mismatch skips MD5 across policies that depend on content equality.
    let task_overwrite = make_metadata_eval_task(MetaConflictPolicy::CloudOverwrite);
    assert_eq!(
        evaluate_cloud_alive_metadata(
            &task_overwrite,
            CloudAliveMetaInput {
                local_path: &local_file,
                cloud_size: local_size + 5,
                cloud_md5: other_md5,
                cloud_mtime: local_mtime,
                allowed_for_upload: false,
            },
        ),
        AliveMetaDecision::OverwriteLocalFromCloud
    );
    assert_eq!(
        evaluate_cloud_alive_metadata(
            &task_local_upload,
            CloudAliveMetaInput {
                local_path: &local_file,
                cloud_size: local_size + 5,
                cloud_md5: other_md5,
                cloud_mtime: local_mtime,
                allowed_for_upload: true,
            },
        ),
        AliveMetaDecision::UploadOverwriteToCloud
    );
    assert_eq!(
        evaluate_cloud_alive_metadata(
            &task_newer,
            CloudAliveMetaInput {
                local_path: &local_file,
                cloud_size: local_size + 5,
                cloud_md5: other_md5,
                cloud_mtime: local_mtime + 60,
                allowed_for_upload: true,
            },
        ),
        AliveMetaDecision::OverwriteLocalFromCloud
    );
    assert_eq!(
        evaluate_cloud_alive_metadata(
            &task_newer,
            CloudAliveMetaInput {
                local_path: &local_file,
                cloud_size: local_size + 5,
                cloud_md5: other_md5,
                cloud_mtime: local_mtime - 60,
                allowed_for_upload: true,
            },
        ),
        AliveMetaDecision::UploadOverwriteToCloud
    );
    assert_eq!(test_md5_calls_for_path(&local_file), 0);

    // Empty cloud MD5 compares byte sizes from the single metadata lookup with zero MD5 reads.
    assert_eq!(
        evaluate_cloud_alive_metadata(
            &task_overwrite,
            CloudAliveMetaInput {
                local_path: &local_file,
                cloud_size: local_size,
                cloud_md5: "",
                cloud_mtime: local_mtime,
                allowed_for_upload: false,
            },
        ),
        AliveMetaDecision::NoOp
    );
    assert_eq!(
        evaluate_cloud_alive_metadata(
            &task_overwrite,
            CloudAliveMetaInput {
                local_path: &local_file,
                cloud_size: local_size + 1,
                cloud_md5: "",
                cloud_mtime: local_mtime,
                allowed_for_upload: false,
            },
        ),
        AliveMetaDecision::OverwriteLocalFromCloud
    );
    assert_eq!(test_md5_calls_for_path(&local_file), 0);

    // Negative cloud size must not short-circuit on size and must fall through to MD5.
    assert_eq!(
        evaluate_cloud_alive_metadata(
            &task_overwrite,
            CloudAliveMetaInput {
                local_path: &local_file,
                cloud_size: -1,
                cloud_md5: &local_md5.to_uppercase(),
                cloud_mtime: local_mtime,
                allowed_for_upload: false,
            },
        ),
        AliveMetaDecision::NoOp
    );
    assert_eq!(test_md5_calls_for_path(&local_file), 1);

    // Same-size file under CloudOverwrite computes MD5 once per evaluation.
    assert_eq!(
        evaluate_cloud_alive_metadata(
            &task_overwrite,
            CloudAliveMetaInput {
                local_path: &local_file,
                cloud_size: local_size,
                cloud_md5: other_md5,
                cloud_mtime: local_mtime,
                allowed_for_upload: false,
            },
        ),
        AliveMetaDecision::OverwriteLocalFromCloud
    );
    assert_eq!(test_md5_calls_for_path(&local_file), 2);
}

#[test]
fn test_evaluate_cloud_alive_metadata_matches_truth_table_exhaustively() {
    use crate::models::MetaConflictPolicy;

    let tmp = tempdir().unwrap();
    let existing = tmp.path().join("episode.nfo");
    let missing = tmp.path().join("missing.nfo");
    let content = b"<episodedetails><title>E01</title></episodedetails>";
    std::fs::write(&existing, content).unwrap();
    let local_size = content.len() as i64;
    let local_md5 = format!("{:x}", Md5::digest(content));
    let other_md5 = "11111111111111111111111111111111";
    let local_mtime = std::fs::metadata(&existing)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;

    let policies = [
        MetaConflictPolicy::CloudOverwrite,
        MetaConflictPolicy::KeepLocal,
        MetaConflictPolicy::LocalUpload,
        MetaConflictPolicy::NewerWins,
    ];
    let mtime_deltas = [-60i64, 0i64, 60i64];

    for policy in policies {
        for download_missing in [false, true] {
            let mut task = make_metadata_eval_task(policy);
            task.download_missing_meta = download_missing;
            for allowed_for_upload in [false, true] {
                for delta in mtime_deltas {
                    let cloud_mtime = local_mtime + delta;

                    // Missing local file
                    let expected_missing = evaluate_alive_metadata(
                        &task,
                        AliveMetaInput {
                            cloud_exists: true,
                            local_exists: false,
                            same_content: false,
                            cloud_mtime,
                            local_mtime: 0,
                            cloud_explicitly_deleted_event: false,
                            allowed_for_upload,
                        },
                    );
                    assert_eq!(
                        evaluate_cloud_alive_metadata(
                            &task,
                            CloudAliveMetaInput {
                                local_path: &missing,
                                cloud_size: local_size,
                                cloud_md5: &local_md5,
                                cloud_mtime,
                                allowed_for_upload,
                            },
                        ),
                        expected_missing
                    );

                    // Existing local file with identical content, same-size diff, and size diff
                    let cases = [
                        (local_size, local_md5.as_str(), true),
                        (local_size, other_md5, false),
                        (local_size + 7, other_md5, false),
                        (-1, local_md5.as_str(), true),
                        (-1, other_md5, false),
                        (local_size, "", true),
                        (local_size + 7, "", false),
                    ];
                    for (cloud_size, cloud_md5, same_content) in cases {
                        let expected = evaluate_alive_metadata(
                            &task,
                            AliveMetaInput {
                                cloud_exists: true,
                                local_exists: true,
                                same_content,
                                cloud_mtime,
                                local_mtime,
                                cloud_explicitly_deleted_event: false,
                                allowed_for_upload,
                            },
                        );
                        assert_eq!(
                            evaluate_cloud_alive_metadata(
                                &task,
                                CloudAliveMetaInput {
                                    local_path: &existing,
                                    cloud_size,
                                    cloud_md5,
                                    cloud_mtime,
                                    allowed_for_upload,
                                },
                            ),
                            expected,
                            "mismatch for policy={policy:?}, upload={allowed_for_upload}, delta={delta}, size={cloud_size}, md5={cloud_md5}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn test_matches_any_paired_stem_edge_cases() {
    let empty: HashSet<String> = HashSet::new();
    assert!(!matches_any_paired_stem("Show.S01E01.nfo", &empty));

    let stems: HashSet<String> = [
        "Show.2024 - S01E01".to_string(),
        "Movie-One".to_string(),
        "E01".to_string(),
    ]
    .into_iter()
    .collect();

    assert!(matches_any_paired_stem("Show.2024 - S01E01.nfo", &stems));
    assert!(matches_any_paired_stem(
        "Show.2024 - S01E01-thumb.jpg",
        &stems
    ));
    assert!(matches_any_paired_stem("Movie-One-320-10.bif", &stems));
    assert!(matches_any_paired_stem("E01.zh-CN.ass", &stems));

    // Leading dot/dash and non-boundary suffixes must not match.
    assert!(!matches_any_paired_stem(".hidden.nfo", &stems));
    assert!(!matches_any_paired_stem("-leading.nfo", &stems));
    assert!(!matches_any_paired_stem("E010.nfo", &stems));
    assert!(!matches_any_paired_stem("E01.strm", &stems));
    assert!(!matches_any_paired_stem("Movie-One-director.nfo", &stems));
}

#[test]
fn test_has_surviving_main_strm_excluding_set_and_aux_case_insensitivity() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();

    assert!(!has_surviving_main_strm_excluding_set(
        &root.join("missing"),
        &HashSet::new()
    ));

    // Case-insensitive auxiliary subdirectories are ignored.
    let show = root.join("Show");
    for aux in ["TRAILERS", "Extras", "SaMpLe"] {
        let aux_dir = show.join(aux);
        std::fs::create_dir_all(&aux_dir).unwrap();
        std::fs::write(aux_dir.join("clip.STRM"), b"u").unwrap();
    }
    assert!(!has_surviving_main_strm_excluding_set(
        &show,
        &HashSet::new()
    ));

    // When the queried directory itself is named `trailers`, its direct .strm counts.
    let trailers_dir = show.join("TRAILERS");
    assert!(has_surviving_main_strm_excluding_set(
        &trailers_dir,
        &HashSet::new()
    ));

    let s1 = show.join("Season 1");
    std::fs::create_dir_all(&s1).unwrap();
    let ep1 = s1.join("E01.strm");
    let ep2 = s1.join("E02.STRM");
    std::fs::write(&ep1, b"u1").unwrap();
    std::fs::write(&ep2, b"u2").unwrap();

    let only_ep1: HashSet<&Path> = [ep1.as_path()].into_iter().collect();
    assert!(has_surviving_main_strm_excluding_set(&show, &only_ep1));

    let both: HashSet<&Path> = [ep1.as_path(), ep2.as_path()].into_iter().collect();
    assert!(!has_surviving_main_strm_excluding_set(&show, &both));
}

#[test]
fn test_parse_season_number_boundaries() {
    assert_eq!(parse_season_number(Path::new("/show/Season 1")), Some(1));
    assert_eq!(parse_season_number(Path::new("/show/Season 01")), Some(1));
    assert_eq!(parse_season_number(Path::new("/show/season10")), Some(10));
    assert_eq!(parse_season_number(Path::new("/show/SEASON   00")), Some(0));
    assert_eq!(parse_season_number(Path::new("/show/S1")), Some(1));
    assert_eq!(parse_season_number(Path::new("/show/s02")), Some(2));
    assert_eq!(parse_season_number(Path::new("/show/S00")), Some(0));

    for non_season in [
        "/show/Specials",
        "/show/Season",
        "/show/Season 1a",
        "/show/S",
        "/show/Extras",
        "/show/Season 1 - Arc",
    ] {
        assert_eq!(
            parse_season_number(Path::new(non_season)),
            None,
            "unexpected season match for {non_season}"
        );
    }
}

#[test]
fn test_gc_single_safety_boundaries_and_public_subdirs() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().join("strm_root");
    let outside = tmp.path().join("outside_root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    // Missing parent directory returns empty without error.
    let missing_ep = root.join("NoSuchShow").join("E01.strm");
    assert!(
        gc_after_strm_deleted(&root, &missing_ep, false, true, false)
            .unwrap()
            .is_empty()
    );

    // Deleted .strm directly inside strm_root cleans paired files but preserves root public assets.
    let root_ep = root.join("RootMovie.strm");
    let root_ep_nfo = root.join("RootMovie.nfo");
    let root_poster = root.join("poster.jpg");
    std::fs::write(&root_ep_nfo, b"nfo").unwrap();
    std::fs::write(&root_poster, b"poster").unwrap();
    let removed_root = gc_after_strm_deleted(&root, &root_ep, false, true, false).unwrap();
    assert!(removed_root.contains(&root_ep_nfo));
    assert!(!root_ep_nfo.exists());
    assert!(root_poster.exists());
    assert!(root.exists());

    // Deleted .strm outside strm_root must never trigger Tier 4 folder cleanup.
    let out_ep = outside.join("OutMovie.strm");
    let out_ep_nfo = outside.join("OutMovie.nfo");
    let out_poster = outside.join("poster.jpg");
    std::fs::write(&out_ep_nfo, b"nfo").unwrap();
    std::fs::write(&out_poster, b"poster").unwrap();
    let removed_out = gc_after_strm_deleted(&root, &out_ep, false, true, false).unwrap();
    assert!(removed_out.contains(&out_ep_nfo));
    assert!(!out_ep_nfo.exists());
    assert!(out_poster.exists());
    assert!(outside.exists());

    // Short S01 dir, unpadded season1-poster.jpg, public subdirs, tech cache, and clean_empty_folders = false.
    let show = root.join("ShortSeasonShow");
    let s1 = show.join("S01");
    let extrafanart = s1.join("extrafanart");
    let trailers = s1.join("trailers");
    std::fs::create_dir_all(&extrafanart).unwrap();
    std::fs::create_dir_all(&trailers).unwrap();
    std::fs::write(show.join("tvshow.nfo"), b"<tvshow/>").unwrap();
    std::fs::write(show.join("season1-poster.jpg"), b"unpadded").unwrap();
    std::fs::write(extrafanart.join("bg.jpg"), b"bg").unwrap();
    std::fs::write(trailers.join("t1.strm"), b"trailer").unwrap();
    std::fs::write(s1.join("orphan-320-10.bif"), b"bif").unwrap();
    std::fs::write(s1.join("orphan-mediainfo.json"), b"{}").unwrap();
    let ep = s1.join("E01.strm");
    std::fs::write(&ep, b"u").unwrap();
    std::fs::remove_file(&ep).unwrap();

    let removed = gc_after_strm_deleted(&root, &ep, false, false, false).unwrap();
    assert!(removed.contains(&extrafanart));
    assert!(removed.contains(&trailers));
    assert!(!extrafanart.exists());
    assert!(!trailers.exists());
    assert!(!s1.join("orphan-320-10.bif").exists());
    assert!(!s1.join("orphan-mediainfo.json").exists());
    assert!(!show.join("season1-poster.jpg").exists());
    assert!(!show.join("tvshow.nfo").exists());
    // Directories are retained when clean_empty_folders = false.
    assert!(s1.exists());
    assert!(show.exists());
}

#[tokio::test]
async fn test_gc_batch_empty_missing_and_multi_season_dry_run_with_subtitles() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();

    // Empty input slices short-circuit cleanly in both sync and async APIs.
    assert!(gc_after_strms_deleted_batch(root, &[], false, true, false)
        .unwrap()
        .is_empty());
    assert!(
        gc_after_strms_deleted_batch_async(root.to_path_buf(), vec![], false, true, false)
            .await
            .unwrap()
            .is_empty()
    );

    // Non-existent parent directory in batch is skipped cleanly.
    let missing_dir_ep = root.join("GhostShow").join("Season 1").join("E01.strm");
    assert!(
        gc_after_strms_deleted_batch(root, &[missing_dir_ep], false, true, false)
            .unwrap()
            .is_empty()
    );

    // Multi-season batch dry-run with subtitle protection across Season 1 and Season 2.
    let show = root.join("MultiSeasonShow");
    let s1 = show.join("Season 1");
    let s2 = show.join("Season 2");
    std::fs::create_dir_all(&s1).unwrap();
    std::fs::create_dir_all(&s2).unwrap();

    std::fs::write(show.join("tvshow.nfo"), b"<tvshow/>").unwrap();
    std::fs::write(show.join("season01-poster.jpg"), b"p1").unwrap();
    std::fs::write(show.join("season2-poster.jpg"), b"p2").unwrap();
    std::fs::write(s1.join("season.nfo"), b"<s1/>").unwrap();
    std::fs::write(s2.join("season.nfo"), b"<s2/>").unwrap();

    let s1_ep = s1.join("MultiSeasonShow - S01E01 - 1080p.strm");
    let s1_nfo = s1.join("MultiSeasonShow - S01E01 - 1080p.nfo");
    let s1_shared_sub = s1.join("MultiSeasonShow - S01E01.zh.srt");
    let s1_shared_thumb = s1.join("MultiSeasonShow - S01E01-thumb.jpg");
    let s2_ep = s2.join("MultiSeasonShow - S02E01.strm");
    let s2_nfo = s2.join("MultiSeasonShow - S02E01.nfo");
    for (p, data) in [
        (&s1_ep, b"u1".as_slice()),
        (&s1_nfo, b"n1"),
        (&s1_shared_sub, b"sub"),
        (&s1_shared_thumb, b"thumb"),
        (&s2_ep, b"u2"),
        (&s2_nfo, b"n2"),
    ] {
        std::fs::write(p, data).unwrap();
    }

    let dry_removed =
        gc_after_strms_deleted_batch(root, &[s1_ep.clone(), s2_ep.clone()], true, true, true)
            .unwrap();
    assert!(dry_removed.contains(&s1_nfo));
    assert!(dry_removed.contains(&s1_shared_thumb));
    assert!(dry_removed.contains(&s2_nfo));
    assert!(dry_removed.contains(&show.join("season01-poster.jpg")));
    assert!(dry_removed.contains(&show.join("season2-poster.jpg")));
    assert!(dry_removed.contains(&show.join("tvshow.nfo")));
    assert!(!dry_removed.contains(&s1_shared_sub));
    // Dry-run must not mutate anything on disk.
    assert!(s1_nfo.exists());
    assert!(show.join("tvshow.nfo").exists());

    // Actual batch deletion after removing .strm files preserves protected shared subtitle.
    std::fs::remove_file(&s1_ep).unwrap();
    std::fs::remove_file(&s2_ep).unwrap();
    gc_after_strms_deleted_batch(root, &[s1_ep, s2_ep], true, true, false).unwrap();
    assert!(!s1_nfo.exists());
    assert!(!s1_shared_thumb.exists());
    assert!(!s2.exists());
    assert!(!show.join("tvshow.nfo").exists());
    assert!(s1_shared_sub.exists());
}

#[test]
fn test_parse_nfo_str_tmdb_priority_and_boundaries() {
    assert_eq!(parse_nfo_str(""), ParsedNfoMetadata::default());
    assert_eq!(
        parse_nfo_str("not valid xml at all <title>unclosed"),
        ParsedNfoMetadata::default()
    );

    // uniqueid with type="tmdb" takes precedence over <tmdbid>.
    let both = r#"
        <movie>
            <uniqueid type="imdb">tt0133093</uniqueid>
            <uniqueid default="true" type='TMDB'>  603  </uniqueid>
            <tmdbid>999</tmdbid>
        </movie>
    "#;
    assert_eq!(parse_nfo_str(both).tmdb_id, Some(603));

    // Falls back to <tmdbid> when only non-TMDB uniqueid tags exist.
    let fallback = r#"
        <tvshow>
            <uniqueid type="tvdb">121361</uniqueid>
            <tmdbid> 1399 </tmdbid>
        </tvshow>
    "#;
    assert_eq!(parse_nfo_str(fallback).tmdb_id, Some(1399));

    // Zero or overflowing numeric IDs are rejected.
    assert_eq!(
        parse_nfo_str(r#"<movie><uniqueid type="tmdb">0</uniqueid></movie>"#).tmdb_id,
        None
    );
    assert_eq!(
        parse_nfo_str(r#"<movie><tmdbid>0</tmdbid></movie>"#).tmdb_id,
        None
    );
    assert_eq!(
        parse_nfo_str(r#"<movie><tmdbid>999999999999999999999999</tmdbid></movie>"#).tmdb_id,
        None
    );
    assert_eq!(
        parse_nfo_str(r#"<movie><uniqueid type="tmdb">abc</uniqueid></movie>"#).tmdb_id,
        None
    );
}

#[test]
fn test_parse_nfo_str_tags_entities_cdata_year_and_season() {
    let xml = r#"
        <tvshow>
            <TITLE><![CDATA[  Tom &amp; Jerry &lt;Classic&gt;  ]]></TITLE>
            <originaltitle>Tom &quot;Cat&quot; &apos;s &#39;Show&#39;</originaltitle>
            <year>2024-01-15</year>
            <status>Continuing</status>
            <plot>Line 1 &amp; more
Line 2 &gt; end</plot>
            <seasonnumber>0</seasonnumber>
        </tvshow>
    "#;
    let parsed = parse_nfo_str(xml);
    assert_eq!(parsed.title, "Tom & Jerry <Classic>");
    assert_eq!(parsed.original_title, "Tom \"Cat\" 's 'Show'");
    assert_eq!(parsed.year, Some(2024));
    assert_eq!(parsed.status, "Continuing");
    assert_eq!(parsed.plot, "Line 1 & more\nLine 2 > end");
    assert_eq!(parsed.season_number, Some(0));

    // Year boundaries (1900..=2100) and <premiered> fallback.
    assert_eq!(parse_nfo_str("<m><year>1900</year></m>").year, Some(1900));
    assert_eq!(parse_nfo_str("<m><year>2100</year></m>").year, Some(2100));
    assert_eq!(parse_nfo_str("<m><year>1899</year></m>").year, None);
    assert_eq!(parse_nfo_str("<m><year>2101</year></m>").year, None);
    assert_eq!(
        parse_nfo_str("<m><year>1899</year><premiered>2023-11-20</premiered></m>").year,
        Some(2023)
    );
    assert_eq!(
        parse_nfo_str("<m><premiered>1850-01-01</premiered></m>").year,
        None
    );

    // Invalid seasonnumber values yield None.
    assert_eq!(
        parse_nfo_str("<s1><seasonnumber>12</seasonnumber></s1>").season_number,
        Some(12)
    );
    assert_eq!(
        parse_nfo_str("<s1><seasonnumber>-1</seasonnumber></s1>").season_number,
        None
    );
    assert_eq!(
        parse_nfo_str("<s1><seasonnumber>special</seasonnumber></s1>").season_number,
        None
    );
}

#[test]
fn test_parse_nfo_file_missing_directory_lossy_utf8_and_size_cap() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();

    assert!(parse_nfo_file(&root.join("missing.nfo")).is_none());
    assert!(parse_nfo_file(root).is_none());

    // Valid UTF-8 file.
    let valid = root.join("movie.nfo");
    std::fs::write(
        &valid,
        "<movie><title>Spirited Away</title><tmdbid>129</tmdbid></movie>",
    )
    .unwrap();
    let parsed = parse_nfo_file(&valid).unwrap();
    assert_eq!(parsed.title, "Spirited Away");
    assert_eq!(parsed.tmdb_id, Some(129));

    // Invalid UTF-8 bytes are decoded lossily without failing.
    let lossy = root.join("lossy.nfo");
    let mut raw = b"<movie><title>Bad".to_vec();
    raw.extend_from_slice(&[0xff, 0xfe]);
    raw.extend_from_slice(b"Title</title><year>2020</year></movie>");
    std::fs::write(&lossy, &raw).unwrap();
    let lossy_parsed = parse_nfo_file(&lossy).unwrap();
    assert!(lossy_parsed.title.starts_with("Bad"));
    assert!(lossy_parsed.title.ends_with("Title"));
    assert_eq!(lossy_parsed.year, Some(2020));

    // Files larger than the 256 KiB read cap are truncated cleanly.
    let huge = root.join("huge.nfo");
    let mut huge_bytes = b"<movie><title>BeforeCap</title>".to_vec();
    huge_bytes.resize(260 * 1024, b' ');
    huge_bytes.extend_from_slice(b"<tmdbid>777</tmdbid></movie>");
    std::fs::write(&huge, &huge_bytes).unwrap();
    let huge_parsed = parse_nfo_file(&huge).unwrap();
    assert_eq!(huge_parsed.title, "BeforeCap");
    assert_eq!(huge_parsed.tmdb_id, None);
}

#[test]
fn test_smart_delete_confinement_missing_and_root_guard() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().join("strm_root");
    let outside = tmp.path().join("outside");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let exts: HashSet<String> = [".nfo", ".jpg"].into_iter().map(String::from).collect();

    // Missing target folder returns default zeros.
    let missing_res =
        smart_delete_local_folder_subtree(&root, &root.join("Missing"), &exts, false, true, false)
            .unwrap();
    assert!(!missing_res.used_direct_fastpath);
    assert_eq!(missing_res.deleted_strm_count, 0);
    assert_eq!(missing_res.deleted_meta_count, 0);
    assert_eq!(missing_res.spared_unmanaged_count, 0);

    // Target outside strm_root is refused without touching disk.
    let outside_file = outside.join("keep.strm");
    std::fs::write(&outside_file, b"u").unwrap();
    let out_res =
        smart_delete_local_folder_subtree(&root, &outside, &exts, false, true, false).unwrap();
    assert!(!out_res.used_direct_fastpath);
    assert_eq!(out_res.deleted_strm_count, 0);
    assert!(outside_file.exists());

    // Targeting strm_root itself must never use direct fastpath or delete strm_root.
    let nested = root.join("Show/Season 1");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(nested.join("E01.strm"), b"u").unwrap();
    std::fs::write(nested.join("E01.nfo"), b"n").unwrap();
    let root_res =
        smart_delete_local_folder_subtree(&root, &root, &exts, false, true, false).unwrap();
    assert!(!root_res.used_direct_fastpath);
    assert_eq!(root_res.deleted_strm_count, 1);
    assert_eq!(root_res.deleted_meta_count, 1);
    assert!(root.exists());
    assert!(!root.join("Show").exists());
}

#[test]
fn test_smart_delete_dry_run_fastpath_and_selective_fallback() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let exts: HashSet<String> = [".nfo"].into_iter().map(String::from).collect();

    // Dry-run on fastpath candidate reports counts and leaves all files intact.
    let dry_fast = root.join("DryFast");
    std::fs::create_dir_all(&dry_fast).unwrap();
    std::fs::write(dry_fast.join("E01.strm"), b"u").unwrap();
    std::fs::write(dry_fast.join("E01.nfo"), b"n").unwrap();
    let r_dry_fast =
        smart_delete_local_folder_subtree(root, &dry_fast, &exts, false, true, true).unwrap();
    assert!(r_dry_fast.used_direct_fastpath);
    assert_eq!(r_dry_fast.deleted_strm_count, 1);
    assert_eq!(r_dry_fast.deleted_meta_count, 1);
    assert!(dry_fast.join("E01.strm").exists());
    assert!(dry_fast.join("E01.nfo").exists());

    // allow_fastpath = false uses selective sweep and prunes empty directories bottom-up.
    let no_fast = root.join("NoFast");
    let no_fast_s1 = no_fast.join("Season 1");
    std::fs::create_dir_all(&no_fast_s1).unwrap();
    std::fs::write(no_fast_s1.join("E01.strm"), b"u").unwrap();
    std::fs::write(no_fast_s1.join("E01.nfo"), b"n").unwrap();
    let r_no_fast =
        smart_delete_local_folder_subtree(root, &no_fast, &exts, false, false, false).unwrap();
    assert!(!r_no_fast.used_direct_fastpath);
    assert_eq!(r_no_fast.deleted_strm_count, 1);
    assert_eq!(r_no_fast.deleted_meta_count, 1);
    assert!(!no_fast.exists());

    // Unmanaged local video file is spared while sibling empty directories are pruned.
    let mixed = root.join("Mixed");
    let keep_dir = mixed.join("Keep");
    let empty_dir = mixed.join("EmptyAfterSweep");
    std::fs::create_dir_all(&keep_dir).unwrap();
    std::fs::create_dir_all(&empty_dir).unwrap();
    std::fs::write(keep_dir.join("local.mkv"), b"video").unwrap();
    std::fs::write(empty_dir.join("E01.strm"), b"u").unwrap();
    std::fs::write(empty_dir.join("E01.nfo"), b"n").unwrap();

    // Dry-run selective sweep counts unmanaged file without deleting anything.
    let r_dry_mixed =
        smart_delete_local_folder_subtree(root, &mixed, &exts, false, true, true).unwrap();
    assert!(!r_dry_mixed.used_direct_fastpath);
    assert_eq!(r_dry_mixed.spared_unmanaged_count, 1);
    assert!(empty_dir.join("E01.strm").exists());

    // Live selective sweep removes managed files and empty sibling dir, preserving local.mkv.
    let r_mixed =
        smart_delete_local_folder_subtree(root, &mixed, &exts, false, true, false).unwrap();
    assert!(!r_mixed.used_direct_fastpath);
    assert_eq!(r_mixed.deleted_strm_count, 1);
    assert_eq!(r_mixed.deleted_meta_count, 1);
    assert_eq!(r_mixed.spared_unmanaged_count, 1);
    assert!(keep_dir.join("local.mkv").exists());
    assert!(!empty_dir.exists());
}

#[test]
fn test_smart_delete_fastpath_tier5_show_root_cascade_and_asset_classification() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let empty_exts: HashSet<String> = HashSet::new();

    // Deleting Season 1 when Season 2 survives keeps show-root public assets.
    let show = root.join("TwoSeasonShow");
    let s1 = show.join("Season 1");
    let s2 = show.join("Season 2");
    let extrafanart = s1.join("EXTRAFANART");
    std::fs::create_dir_all(&extrafanart).unwrap();
    std::fs::create_dir_all(&s2).unwrap();
    std::fs::write(show.join("tvshow.nfo"), b"<tvshow/>").unwrap();
    std::fs::write(show.join("poster.jpg"), b"p").unwrap();
    // Stream tech cache, public file, and public subdir file are classified as managed even with empty exts.
    std::fs::write(s1.join("E01.strm"), b"u1").unwrap();
    std::fs::write(s1.join("E01-mediainfo.json"), b"{}").unwrap();
    std::fs::write(s1.join("theme.mp3"), b"audio").unwrap();
    std::fs::write(extrafanart.join("art.custom"), b"art").unwrap();
    std::fs::write(s2.join("E01.strm"), b"u2").unwrap();

    let r1 = smart_delete_local_folder_subtree(root, &s1, &empty_exts, true, true, false).unwrap();
    assert!(r1.used_direct_fastpath);
    assert_eq!(r1.deleted_strm_count, 1);
    assert_eq!(r1.deleted_meta_count, 3);
    assert!(!s1.exists());
    assert!(show.join("tvshow.nfo").exists());
    assert!(show.join("poster.jpg").exists());

    // Deleting the last surviving season cascades Tier 5 cleanup to show_root.
    let r2 = smart_delete_local_folder_subtree(root, &s2, &empty_exts, true, true, false).unwrap();
    assert!(r2.used_direct_fastpath);
    assert_eq!(r2.deleted_strm_count, 1);
    // tvshow.nfo, poster.jpg, and the emptied show directory are accounted for in extra cleanup.
    assert!(r2.deleted_meta_count >= 2);
    assert!(!s2.exists());
    assert!(!show.exists());
}

#[test]
fn test_matcher_patterns_stream_cache_subtitles_and_shared_prefix() {
    // Stream tech cache detection.
    for cache_name in [
        "Movie-mediainfo.json",
        "Movie.MEDIAINFO.JSON",
        "Movie-320-10.bif",
        "Movie.BIF",
        "Movie.trickplay",
        "Movie.TrickPlay",
    ] {
        assert!(
            is_stream_tech_cache(cache_name),
            "expected stream cache match for {cache_name}"
        );
    }
    for non_cache in [
        "mediainfo.json",
        "Movie.json",
        "Movie.nfo",
        "Movie.bif.bak",
        "",
    ] {
        assert!(
            !is_stream_tech_cache(non_cache),
            "unexpected stream cache match for {non_cache}"
        );
    }

    // Subtitle detection across all supported extensions and casings.
    for sub in [
        "a.ass",
        "a.SRT",
        "a.ssa",
        "a.SuP",
        "a.sub",
        "a.IDX",
        "a.zh-CN.vtt",
    ] {
        assert!(is_subtitle_file(sub), "expected subtitle match for {sub}");
    }
    for non_sub in ["a.nfo", "a.strm", "a.txt", "ass", ""] {
        assert!(
            !is_subtitle_file(non_sub),
            "unexpected subtitle match for {non_sub}"
        );
    }

    // Shared episode and movie multi-version prefix extraction.
    assert_eq!(
        extract_shared_episode_or_base_prefix("凡人修仙传 - S01E01 - 2160p.WEB-DL").as_deref(),
        Some("凡人修仙传 - S01E01")
    );
    assert_eq!(
        extract_shared_episode_or_base_prefix("Show.s1e1000.1080p").as_deref(),
        Some("Show.s1e1000")
    );
    assert_eq!(
        extract_shared_episode_or_base_prefix("Movie Name (2024) - 2160p Bluray").as_deref(),
        Some("Movie Name (2024)")
    );
    // Exact episode stem with no variant suffix falls through to movie " - " split when present.
    assert_eq!(
        extract_shared_episode_or_base_prefix("Show - S01E01").as_deref(),
        Some("Show")
    );
    assert_eq!(extract_shared_episode_or_base_prefix("S01E01"), None);
    assert_eq!(extract_shared_episode_or_base_prefix(" - 1080p"), None);
    assert_eq!(extract_shared_episode_or_base_prefix("SingleMovie"), None);
    assert_eq!(extract_shared_episode_or_base_prefix(""), None);

    // Stem pairing edge cases: empty stem, exact match, uppercase .STRM, all dash suffixes, Unicode.
    assert!(!is_paired_to_stem("Movie.nfo", ""));
    assert!(!is_paired_to_stem("Movie", "Movie"));
    assert!(!is_paired_to_stem("Movie.STRM", "Movie"));
    assert!(is_paired_to_stem("Café.nfo", "Café"));
    assert!(!is_paired_to_stem("Café2.nfo", "Café"));
    assert!(is_paired_to_stem("Movie-320-10.BIF", "Movie"));
    assert!(!is_paired_to_stem("Movie-320-10.jpg", "Movie"));
    for suffix in [
        "-thumb.jpg",
        "-POSTER.PNG",
        "-fanart.jpg",
        "-banner.jpg",
        "-landscape.jpg",
        "-clearlogo.png",
        "-clearart.png",
        "-logo.png",
        "-disc.png",
        "-backdrop.jpg",
        "-mediainfo.json",
    ] {
        let candidate = format!("Film{suffix}");
        assert!(
            is_paired_to_stem(&candidate, "Film"),
            "expected paired match for {candidate}"
        );
    }
}

#[test]
fn test_surviving_strm_ignores_directory_named_dot_strm() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("fake.strm")).unwrap();
    assert!(!has_surviving_main_strm(root));
    assert_eq!(count_surviving_main_strms(root), 0);
}

#[test]
fn test_gc_single_edge_cases_identical_stem_subdir_guard_and_show_root_boundary() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();

    // Path without parent or without file_stem returns empty without error.
    assert!(
        gc_after_strm_deleted(root, Path::new("/"), false, true, false)
            .unwrap()
            .is_empty()
    );
    assert!(
        gc_after_strm_deleted(root, Path::new(""), false, true, false)
            .unwrap()
            .is_empty()
    );

    // Identical-stem surviving .STRM (different casing) short-circuits GC immediately.
    let dup_dir = root.join("DupStem");
    std::fs::create_dir_all(&dup_dir).unwrap();
    let lower_strm = dup_dir.join("Ep01.strm");
    let upper_strm = dup_dir.join("Ep01.STRM");
    let ep_nfo = dup_dir.join("Ep01.nfo");
    std::fs::write(&upper_strm, b"alive").unwrap();
    std::fs::write(&ep_nfo, b"nfo").unwrap();
    let removed_dup = gc_after_strm_deleted(root, &lower_strm, false, true, false).unwrap();
    assert!(removed_dup.is_empty());
    assert!(ep_nfo.exists());

    // Surviving .strm in a non-ignored child directory blocks Tier 4 cleanup of parent_dir.
    let show_nested = root.join("NestedGuard");
    let child = show_nested.join("BonusDisc");
    std::fs::create_dir_all(&child).unwrap();
    let top_ep = show_nested.join("Main.strm");
    let top_nfo = show_nested.join("Main.nfo");
    let top_poster = show_nested.join("poster.jpg");
    std::fs::write(&top_nfo, b"nfo").unwrap();
    std::fs::write(&top_poster, b"poster").unwrap();
    std::fs::write(child.join("Extra.strm"), b"alive").unwrap();
    let removed_nested = gc_after_strm_deleted(root, &top_ep, false, true, false).unwrap();
    assert!(removed_nested.contains(&top_nfo));
    assert!(!top_nfo.exists());
    assert!(top_poster.exists());

    // Movie folder directly under strm_root cleans MovieDir (Tier 4) without touching strm_root (Tier 5 guard).
    let root_poster = root.join("poster.jpg");
    std::fs::write(&root_poster, b"root-poster").unwrap();
    let movie_dir = root.join("SoloMovie");
    std::fs::create_dir_all(&movie_dir).unwrap();
    let movie_ep = movie_dir.join("SoloMovie.strm");
    let movie_nfo = movie_dir.join("movie.nfo");
    let movie_unmanaged = movie_dir.join("notes.txt");
    std::fs::write(&movie_nfo, b"<movie/>").unwrap();
    std::fs::write(&movie_unmanaged, b"keep-me").unwrap();
    gc_after_strm_deleted(root, &movie_ep, false, true, false).unwrap();
    assert!(!movie_nfo.exists());
    assert!(movie_unmanaged.exists());
    assert!(movie_dir.exists());
    assert!(root_poster.exists());

    // Season 0 (S00) cleans both season00-* and season0-* artwork in show_root.
    let specials_show = root.join("SpecialsShow");
    let s0 = specials_show.join("S00");
    std::fs::create_dir_all(&s0).unwrap();
    let s0_ep = s0.join("SpecialsShow - S00E01.strm");
    std::fs::write(specials_show.join("season00-poster.jpg"), b"p00").unwrap();
    std::fs::write(specials_show.join("season0-banner.jpg"), b"p0").unwrap();
    std::fs::write(specials_show.join("tvshow.nfo"), b"<tvshow/>").unwrap();
    gc_after_strm_deleted(root, &s0_ep, false, true, false).unwrap();
    assert!(!specials_show.exists());
}

#[test]
fn test_gc_batch_edge_cases_duplicates_nested_dirs_and_flags() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().join("strm_root");
    let outside = tmp.path().join("outside");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    // Duplicate deleted paths and nested directories (Season 1 + parent Show) are deduplicated and ordered deepest-first.
    let show = root.join("NestedBatch");
    let s1 = show.join("Season 1");
    std::fs::create_dir_all(&s1).unwrap();
    let s1_ep = s1.join("NestedBatch - S01E01 - 1080p.strm");
    let s1_nfo = s1.join("NestedBatch - S01E01 - 1080p.nfo");
    let s1_sub = s1.join("NestedBatch - S01E01 - 1080p.srt");
    let top_ep = show.join("NestedBatch - Special.strm");
    let top_nfo = show.join("NestedBatch - Special.nfo");
    std::fs::write(&s1_nfo, b"n1").unwrap();
    std::fs::write(&s1_sub, b"sub").unwrap();
    std::fs::write(&top_nfo, b"n2").unwrap();
    std::fs::write(show.join("tvshow.nfo"), b"<tvshow/>").unwrap();

    // Also include a path outside strm_root to verify Tier 4 does not touch outside folder assets.
    let out_ep = outside.join("Out.strm");
    let out_nfo = outside.join("Out.nfo");
    let out_poster = outside.join("poster.jpg");
    std::fs::write(&out_nfo, b"out").unwrap();
    std::fs::write(&out_poster, b"poster").unwrap();

    // Passing duplicate s1_ep with protect_subtitles = false and clean_empty_folders = false.
    let removed = gc_after_strms_deleted_batch(
        &root,
        &[s1_ep.clone(), s1_ep, top_ep, out_ep],
        false,
        false,
        false,
    )
    .unwrap();
    let unique_count: HashSet<&PathBuf> = removed.iter().collect();
    assert_eq!(unique_count.len(), removed.len());
    assert!(!s1_nfo.exists());
    assert!(!s1_sub.exists());
    assert!(!top_nfo.exists());
    assert!(!show.join("tvshow.nfo").exists());
    // clean_empty_folders = false preserves empty directories.
    assert!(s1.exists());
    assert!(show.exists());
    // Outside paired metadata removed, outside folder public asset preserved.
    assert!(!out_nfo.exists());
    assert!(out_poster.exists());

    // Surviving identical-stem .STRM in batch skips that directory cleanly.
    let alive_dir = root.join("AliveStem");
    std::fs::create_dir_all(&alive_dir).unwrap();
    let del_ep = alive_dir.join("Movie.strm");
    std::fs::write(alive_dir.join("Movie.STRM"), b"alive").unwrap();
    let alive_nfo = alive_dir.join("Movie.nfo");
    std::fs::write(&alive_nfo, b"nfo").unwrap();
    let res_alive = gc_after_strms_deleted_batch(&root, &[del_ep], false, true, false).unwrap();
    assert!(res_alive.is_empty());
    assert!(alive_nfo.exists());
}

#[test]
fn test_evaluate_alive_metadata_state1_and_state5_local_only_exhaustive() {
    use crate::models::{MetaConflictPolicy, MetaLocalOnlyPolicy};

    let mut task = make_metadata_eval_task(MetaConflictPolicy::KeepLocal);

    // State 1: neither cloud nor local exists -> always NoOp.
    assert_eq!(
        evaluate_alive_metadata(
            &task,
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

    // State 5: cloud_exists = false, local_exists = true across all MetaLocalOnlyPolicy variants.
    let cases = [
        (
            MetaLocalOnlyPolicy::DeleteLocal,
            false,
            false,
            AliveMetaDecision::DeleteLocal,
        ),
        (
            MetaLocalOnlyPolicy::DeleteLocal,
            true,
            true,
            AliveMetaDecision::DeleteLocal,
        ),
        (
            MetaLocalOnlyPolicy::KeepLocal,
            false,
            true,
            AliveMetaDecision::NoOp,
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
            false,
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
        (
            MetaLocalOnlyPolicy::UploadToCloud,
            true,
            true,
            AliveMetaDecision::DeleteLocal,
        ),
        (
            MetaLocalOnlyPolicy::UploadToCloud,
            true,
            false,
            AliveMetaDecision::DeleteLocal,
        ),
    ];

    for (policy, cloud_deleted, allowed_for_upload, expected) in cases {
        task.local_only_policy = policy;
        assert_eq!(
            evaluate_alive_metadata(
                &task,
                AliveMetaInput {
                    cloud_exists: false,
                    local_exists: true,
                    same_content: false,
                    cloud_mtime: 0,
                    local_mtime: 100,
                    cloud_explicitly_deleted_event: cloud_deleted,
                    allowed_for_upload,
                },
            ),
            expected,
            "mismatch for local_only_policy={policy:?}, cloud_deleted={cloud_deleted}, allowed={allowed_for_upload}"
        );
    }
}

#[tokio::test]
async fn test_sync_hash_and_reconcile_error_paths() {
    use crate::models::MetaConflictPolicy;

    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let missing = root.join("does-not-exist.nfo");

    // compute_file_md5 and compute_file_md5_async fail on missing files and directories.
    assert!(compute_file_md5(&missing).is_err());
    assert!(compute_file_md5(root).is_err());
    assert!(compute_file_md5_async(missing).await.is_err());
    assert!(compute_file_md5_async(root.to_path_buf()).await.is_err());

    // Negative cloud_size with empty cloud_md5 treats content as different without hashing.
    let local_file = root.join("item.nfo");
    std::fs::write(&local_file, b"<movie/>").unwrap();
    test_reset_md5_calls_for_path(&local_file);
    let task_overwrite = make_metadata_eval_task(MetaConflictPolicy::CloudOverwrite);
    assert_eq!(
        evaluate_cloud_alive_metadata(
            &task_overwrite,
            CloudAliveMetaInput {
                local_path: &local_file,
                cloud_size: -1,
                cloud_md5: "",
                cloud_mtime: 0,
                allowed_for_upload: false,
            },
        ),
        AliveMetaDecision::OverwriteLocalFromCloud
    );
    assert_eq!(test_md5_calls_for_path(&local_file), 0);

    // When local_path is a directory, MD5 error gracefully falls back to diff_decision.
    assert_eq!(
        evaluate_cloud_alive_metadata(
            &task_overwrite,
            CloudAliveMetaInput {
                local_path: root,
                cloud_size: -1,
                cloud_md5: "d41d8cd98f00b204e9800998ecf8427e",
                cloud_mtime: 0,
                allowed_for_upload: false,
            },
        ),
        AliveMetaDecision::OverwriteLocalFromCloud
    );
}

#[test]
fn test_nfo_numeric_entities_attributes_and_directory_rejection() {
    let xml = r#"<tvshow>
        <uniqueid type="tmdb" default="true">98765</uniqueid>
        <title lang="zh-CN"><![CDATA[孤独摇滚 &amp; 乐队]]></title>
        <originaltitle lang="ja">ぼっち&#x27;ざ&#38;ろっく</originaltitle>
        <year type="release">2022</year>
        <plot><![CDATA[A &lt; B &amp; C]]></plot>
        <genre id="1">动画 &amp; 音乐</genre>
        <genre id="2">动画 &amp; 音乐</genre>
    </tvshow>"#;
    let parsed = parse_nfo_str(xml);
    assert_eq!(parsed.tmdb_id, Some(98765));
    assert_eq!(parsed.title, "孤独摇滚 & 乐队");
    assert_eq!(parsed.plot, "A < B & C");
    // Numeric character references decode properly alongside attributes.
    assert_eq!(parsed.original_title, "ぼっち'ざ&ろっく");
    assert_eq!(parsed.year, Some(2022));
    assert_eq!(parsed.genres, vec!["动画 & 音乐"]);

    // Directory path must return None without failing awkwardly.
    let tmp = tempdir().unwrap();
    assert!(parse_nfo_file(tmp.path()).is_none());
}

#[test]
fn test_gc_tier5_preserves_season_prefixed_subdirectories() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let show = root.join("ShowSubdir");
    let s1 = show.join("Season 1");
    let s1_extras = show.join("season01-extras");
    std::fs::create_dir_all(&s1).unwrap();
    std::fs::create_dir_all(&s1_extras).unwrap();

    let ep1 = s1.join("S01E01.strm");
    let keep_s2 = show.join("Season 2");
    std::fs::create_dir_all(&keep_s2).unwrap();
    std::fs::write(keep_s2.join("S02E01.strm"), b"keep").unwrap();
    std::fs::write(show.join("season01-poster.jpg"), b"poster").unwrap();
    std::fs::write(s1_extras.join("bonus.mkv"), b"local-bonus").unwrap();
    std::fs::write(&ep1, b"ep1").unwrap();
    std::fs::remove_file(&ep1).unwrap();

    gc_after_strm_deleted(root, &ep1, false, true, false).unwrap();
    assert!(!show.join("season01-poster.jpg").exists());
    assert!(s1_extras.exists());
    assert!(s1_extras.join("bonus.mkv").exists());
}

#[cfg(unix)]
#[test]
fn test_folder_delete_and_gc_refuse_symlink_ancestor_escape() {
    use std::os::unix::fs::symlink;

    let tmp = tempdir().unwrap();
    let root = tmp.path().join("strm_root");
    let outside = tmp.path().join("outside_secret");
    let outside_sub = outside.join("Season 1");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside_sub).unwrap();
    std::fs::write(outside_sub.join("E01.strm"), b"u").unwrap();
    std::fs::write(outside_sub.join("poster.jpg"), b"keep").unwrap();
    std::fs::write(outside.join("tvshow.nfo"), b"keep").unwrap();

    let escape_link = root.join("linked_show");
    symlink(&outside, &escape_link).unwrap();

    // smart_delete_local_folder_subtree must refuse intermediate symlink ancestor.
    let target_via_link = escape_link.join("Season 1");
    let exts: HashSet<String> = [".nfo", ".jpg"].into_iter().map(String::from).collect();
    let res = smart_delete_local_folder_subtree(&root, &target_via_link, &exts, false, true, false)
        .unwrap();
    assert!(!res.used_direct_fastpath);
    assert_eq!(res.deleted_strm_count, 0);
    assert!(outside_sub.join("E01.strm").exists());
    assert!(outside_sub.join("poster.jpg").exists());

    // gc_after_strm_deleted must refuse Tier 4/5 public asset cleanup via symlink ancestor.
    let deleted_via_link = target_via_link.join("E01.strm");
    std::fs::remove_file(&deleted_via_link).unwrap();
    gc_after_strm_deleted(&root, &deleted_via_link, false, true, false).unwrap();
    assert!(outside_sub.join("poster.jpg").exists());
    assert!(outside.join("tvshow.nfo").exists());

    // has_surviving_main_strm must not follow a symlinked root directory.
    std::fs::write(outside_sub.join("E02.strm"), b"u").unwrap();
    assert!(!has_surviving_main_strm(&escape_link));
}
