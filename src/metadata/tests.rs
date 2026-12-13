use super::matcher::has_surviving_main_strm_excluding;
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

    // 1. dry_run = true on 1080p: reports paired files without deleting anything on disk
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

    // 2. Delete 1080p with protect_subtitles = true -> subtitle kept, 2160p & shared thumb kept
    std::fs::remove_file(&e01_1080).unwrap();
    gc_after_strm_deleted(root, &e01_1080, true, true, false).unwrap();
    assert!(!s1.join("CascadeShow - S01E01 - 1080p.nfo").exists());
    assert!(s1.join("CascadeShow - S01E01 - 1080p.zh.ass").exists());
    assert!(s1.join("CascadeShow - S01E01 - 2160p.nfo").exists());
    assert!(s1.join("CascadeShow - S01E01-thumb.jpg").exists());

    // 3. Delete 2160p with protect_subtitles = true -> Season 1 empties, shared thumb + season.nfo +
    //    season01-poster.jpg removed, protected subtitle preserved (so s1 dir stays), and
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

    // 4. Delete Season 2 episode -> show_root cascades (tvshow.nfo & season02-poster removed,
    //    s2 removed, show stays only because protected subtitle inside s1 remains)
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

    // 1. compute_file_md5_async
    let sample = root.join("sample.nfo");
    std::fs::write(&sample, b"<movie><title>Async</title></movie>").unwrap();
    let sync_md5 = compute_file_md5(&sample).unwrap();
    let async_md5 = compute_file_md5_async(sample.clone()).await.unwrap();
    assert_eq!(async_md5, sync_md5);

    // 2. smart_delete_local_folder_subtree_async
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

    // 3. gc_after_strms_deleted_batch_async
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
