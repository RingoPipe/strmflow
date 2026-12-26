#[cfg(windows)]
use super::batch::stage_local_temp_renames;
use super::batch::{commit_staged_local_renames, has_remaining_staged_tmp_entries};
use super::journal::{
    compact_local_rename_tmp_name, remove_local_rename_journal,
    validate_journal_entry_for_recovery, write_local_rename_journal, LocalRenameJournal,
    LocalRenameJournalEntry, LOCAL_RENAME_TMP_PREFIX, RENAME_JOURNAL_DIR_NAME,
};
use super::*;
use crate::filemanager::types::FmOpResult;

#[test]
fn test_recover_local_batch_rename_journals_rolls_back_stranded_tmp() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();

    let src_path = media_dir.join("ep01.mkv");
    let tmp_path = media_dir.join(".__sf_tmp_deadbeef_S01E01.mkv");
    let final_dst = media_dir.join("S01E01.mkv");
    std::fs::write(&tmp_path, b"VIDEO_DATA").unwrap();

    let journal_path = write_local_rename_journal(
        &data_dir,
        &[StagedLocalRename {
            src: src_path.clone(),
            tmp: tmp_path.clone(),
            final_dst,
            old_name: "ep01.mkv".into(),
            new_name: "S01E01.mkv".into(),
        }],
    )
    .unwrap();
    assert!(journal_path.exists());

    let report = recover_local_batch_rename_journals(&data_dir);
    assert_eq!(report.rolled_back, 1);
    assert_eq!(report.collisions, 0);
    assert_eq!(report.errors, 0);
    assert_eq!(report.journals_cleaned, 1);
    assert!(!tmp_path.exists());
    assert_eq!(std::fs::read(&src_path).unwrap(), b"VIDEO_DATA");
    assert!(!journal_path.exists());
}

#[test]
fn test_recover_local_batch_rename_journals_preserves_files_on_collision() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();

    let src_path = media_dir.join("ep02.mkv");
    let tmp_path = media_dir.join(".__sf_tmp_cafebabe_S01E02.mkv");
    let final_dst = media_dir.join("S01E02.mkv");
    std::fs::write(&src_path, b"EXISTING_SRC").unwrap();
    std::fs::write(&tmp_path, b"STRANDED_TMP").unwrap();

    let journal_path = write_local_rename_journal(
        &data_dir,
        &[StagedLocalRename {
            src: src_path.clone(),
            tmp: tmp_path.clone(),
            final_dst,
            old_name: "ep02.mkv".into(),
            new_name: "S01E02.mkv".into(),
        }],
    )
    .unwrap();

    let report = recover_local_batch_rename_journals(&data_dir);
    assert_eq!(report.rolled_back, 0);
    assert_eq!(report.collisions, 1);
    assert_eq!(report.errors, 0);
    assert_eq!(report.journals_cleaned, 0);
    assert_eq!(std::fs::read(&src_path).unwrap(), b"EXISTING_SRC");
    assert_eq!(std::fs::read(&tmp_path).unwrap(), b"STRANDED_TMP");
    assert!(journal_path.exists());
}

#[test]
fn test_recover_local_batch_rename_journals_rejects_unvalidated_entries() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let dir_a = tmp.path().join("dir_a");
    let dir_b = tmp.path().join("dir_b");
    std::fs::create_dir_all(data_dir.join(RENAME_JOURNAL_DIR_NAME)).unwrap();
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();

    let non_tmp_file = dir_a.join("user_file.mkv");
    let target_a = dir_a.join("restored_a.mkv");
    std::fs::write(&non_tmp_file, b"USER").unwrap();

    let cross_dir_tmp = dir_a.join(".__sf_tmp_deadbeef_cross.mkv");
    let cross_dir_src = dir_b.join("cross.mkv");
    std::fs::write(&cross_dir_tmp, b"CROSS").unwrap();

    let protected_tmp = PathBuf::from("/etc/.__sf_tmp_deadbeef_shadow");
    let protected_src = PathBuf::from("/etc/shadow_target");

    let journal = LocalRenameJournal {
        version: 1,
        created_at: chrono::Utc::now().to_rfc3339(),
        entries: vec![
            LocalRenameJournalEntry {
                src: target_a.clone(),
                tmp: non_tmp_file.clone(),
                final_dst: dir_a.join("final_a.mkv"),
            },
            LocalRenameJournalEntry {
                src: cross_dir_src.clone(),
                tmp: cross_dir_tmp.clone(),
                final_dst: dir_b.join("final_cross.mkv"),
            },
            LocalRenameJournalEntry {
                src: protected_src,
                tmp: protected_tmp,
                final_dst: PathBuf::from("/etc/final_shadow"),
            },
        ],
    };
    let journal_path = data_dir
        .join(RENAME_JOURNAL_DIR_NAME)
        .join("batch_unvalidated.json");
    std::fs::write(&journal_path, serde_json::to_vec(&journal).unwrap()).unwrap();

    let report = recover_local_batch_rename_journals(&data_dir);
    assert_eq!(report.rolled_back, 0);
    assert_eq!(report.collisions, 0);
    assert_eq!(report.errors, 3);
    assert_eq!(report.journals_cleaned, 0);
    assert!(non_tmp_file.exists());
    assert!(!target_a.exists());
    assert!(cross_dir_tmp.exists());
    assert!(!cross_dir_src.exists());
    assert!(journal_path.exists());
}

#[test]
fn test_commit_staged_local_renames_detects_unresolved_tmp_after_failed_rollback() {
    let tmp = tempfile::tempdir().unwrap();
    let media_dir = tmp.path().join("media");
    std::fs::create_dir_all(&media_dir).unwrap();

    let src_path = media_dir.join("ep01.mkv");
    let tmp_path = media_dir.join(".__sf_tmp_deadbeef_S01E01.mkv");
    let final_dst = media_dir.join("S01E01.mkv");
    std::fs::write(&src_path, b"BLOCKING_SRC").unwrap();
    std::fs::write(&tmp_path, b"STAGED_DATA").unwrap();
    std::fs::write(&final_dst, b"EXISTING_FINAL").unwrap();

    let staged = vec![StagedLocalRename {
        src: src_path,
        tmp: tmp_path.clone(),
        final_dst,
        old_name: "ep01.mkv".into(),
        new_name: "S01E01.mkv".into(),
    }];
    let mut out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    let all_resolved = commit_staged_local_renames(&staged, &mut out);
    assert!(!all_resolved);
    assert!(has_remaining_staged_tmp_entries(&staged));
    assert!(tmp_path.exists());
    assert_eq!(out.failed, 1);
}

#[test]
fn test_compact_local_rename_tmp_name_format() {
    let name = compact_local_rename_tmp_name();
    assert!(name.starts_with(LOCAL_RENAME_TMP_PREFIX));
    assert_eq!(name.len(), 20, "staged temp name must be 20 chars");
    let hex = &name[LOCAL_RENAME_TMP_PREFIX.len()..];
    assert!(hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
}

#[test]
fn test_rename_local_path_pair_case_only_two_step_and_collision_rejection() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("movie.strm");
    let dst_case = tmp.path().join("Movie.strm");
    std::fs::write(&src, b"STRM_CONTENT").unwrap();

    // Exact same path is a no-op.
    rename_local_path_pair(&src, &src, "movie.strm", true).unwrap();
    assert!(src.exists());

    // Case-only rename executes via two-step temporary rename.
    rename_local_path_pair(&src, &dst_case, "Movie.strm", true).unwrap();
    assert!(dst_case.exists());
    assert_eq!(std::fs::read(&dst_case).unwrap(), b"STRM_CONTENT");

    // Distinct existing target file is still rejected.
    let other = tmp.path().join("other.strm");
    std::fs::write(&other, b"OTHER").unwrap();
    let err = rename_local_path_pair(&dst_case, &other, "other.strm", false).unwrap_err();
    assert!(err.to_string().contains("已存在"));
    assert_eq!(std::fs::read(&other).unwrap(), b"OTHER");

    // Case-only branch also rejects an existing distinct destination and rolls back src.
    let err_case = rename_local_path_pair(&dst_case, &other, "other.strm", true).unwrap_err();
    assert!(err_case.to_string().contains("已存在"));
    assert_eq!(std::fs::read(&dst_case).unwrap(), b"STRM_CONTENT");
    assert_eq!(std::fs::read(&other).unwrap(), b"OTHER");
}

#[cfg(windows)]
#[test]
fn test_windows_long_path_staged_local_rename_roundtrip() {
    let tmp = tempfile::tempdir().unwrap();
    let mut deep = tmp.path().to_path_buf();
    for i in 0..6 {
        deep.push(format!("rename_dir_{}_{}", i, "r".repeat(42)));
    }
    std::fs::create_dir_all(to_windows_io_path(&deep)).unwrap();

    let src_path = deep.join("original_long_episode_name.mkv");
    let tmp_path = deep.join(compact_local_rename_tmp_name());
    let final_dst = deep.join("renamed_long_episode_name.mkv");
    assert!(final_dst.to_string_lossy().encode_utf16().count() > 260);
    std::fs::write(to_windows_io_path(&src_path), b"EPISODE").unwrap();

    let mut out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    let staged = stage_local_temp_renames(
        vec![StagedLocalRename {
            src: src_path.clone(),
            tmp: tmp_path.clone(),
            final_dst: final_dst.clone(),
            old_name: "original_long_episode_name.mkv".into(),
            new_name: "renamed_long_episode_name.mkv".into(),
        }],
        &mut out,
    );
    assert_eq!(staged.len(), 1);
    assert!(commit_staged_local_renames(&staged, &mut out));
    assert_eq!(out.succeeded, 1);
    assert_eq!(out.failed, 0);
    assert_eq!(
        std::fs::read(to_windows_io_path(&final_dst)).unwrap(),
        b"EPISODE"
    );
}

#[test]
fn test_validate_journal_entry_for_recovery_covers_all_rejection_branches() {
    let dir = PathBuf::from("/media/shows");
    let valid_entry = LocalRenameJournalEntry {
        src: dir.join("ep01.mkv"),
        tmp: dir.join(".__sf_tmp_0123456789ab"),
        final_dst: dir.join("S01E01.mkv"),
    };
    assert!(validate_journal_entry_for_recovery(&valid_entry).is_ok());

    // Relative dot and parent traversal components are rejected.
    let dot_tmp = LocalRenameJournalEntry {
        tmp: PathBuf::from("./.__sf_tmp_0123456789ab"),
        ..valid_entry.clone()
    };
    assert!(validate_journal_entry_for_recovery(&dot_tmp)
        .unwrap_err()
        .contains("dot or parent"));

    let parent_src = LocalRenameJournalEntry {
        src: PathBuf::from("/media/shows/../ep01.mkv"),
        ..valid_entry.clone()
    };
    assert!(validate_journal_entry_for_recovery(&parent_src)
        .unwrap_err()
        .contains("dot or parent"));

    // Missing tmp or src filename is rejected.
    let no_tmp_name = LocalRenameJournalEntry {
        tmp: PathBuf::from("/"),
        ..valid_entry.clone()
    };
    assert_eq!(
        validate_journal_entry_for_recovery(&no_tmp_name).unwrap_err(),
        "missing tmp filename"
    );

    let no_src_name = LocalRenameJournalEntry {
        src: PathBuf::from("/"),
        ..valid_entry.clone()
    };
    assert_eq!(
        validate_journal_entry_for_recovery(&no_src_name).unwrap_err(),
        "missing src filename"
    );

    // Non-tmp prefix is rejected.
    let wrong_prefix = LocalRenameJournalEntry {
        tmp: dir.join("ordinary.mkv"),
        ..valid_entry.clone()
    };
    assert_eq!(
        validate_journal_entry_for_recovery(&wrong_prefix).unwrap_err(),
        "tmp filename does not start with .__sf_tmp_"
    );

    // Missing parent directory (bare filename) is rejected.
    let bare_tmp = LocalRenameJournalEntry {
        tmp: PathBuf::from(".__sf_tmp_0123456789ab"),
        src: PathBuf::from("ep01.mkv"),
        final_dst: PathBuf::from("S01E01.mkv"),
    };
    assert_eq!(
        validate_journal_entry_for_recovery(&bare_tmp).unwrap_err(),
        "missing tmp parent directory"
    );

    // Mismatched parents are rejected.
    let diff_parent = LocalRenameJournalEntry {
        src: PathBuf::from("/media/other/ep01.mkv"),
        ..valid_entry.clone()
    };
    assert!(validate_journal_entry_for_recovery(&diff_parent)
        .unwrap_err()
        .contains("exact same parent"));

    // Protected system paths are rejected.
    let protected = LocalRenameJournalEntry {
        src: PathBuf::from("/etc/passwd"),
        tmp: PathBuf::from("/etc/.__sf_tmp_0123456789ab"),
        final_dst: PathBuf::from("/etc/passwd.bak"),
    };
    assert!(validate_journal_entry_for_recovery(&protected)
        .unwrap_err()
        .contains("protected system path"));

    // Non-rooted multi-segment relative paths are rejected.
    let relative_pair = LocalRenameJournalEntry {
        src: PathBuf::from("relative/shows/ep01.mkv"),
        tmp: PathBuf::from("relative/shows/.__sf_tmp_0123456789ab"),
        final_dst: PathBuf::from("relative/shows/S01E01.mkv"),
    };
    assert_eq!(
        validate_journal_entry_for_recovery(&relative_pair).unwrap_err(),
        "journal paths must be rooted"
    );

    // Identical tmp and src paths are rejected.
    let same_path = LocalRenameJournalEntry {
        src: dir.join(".__sf_tmp_0123456789ab"),
        tmp: dir.join(".__sf_tmp_0123456789ab"),
        final_dst: dir.join("S01E01.mkv"),
    };
    assert_eq!(
        validate_journal_entry_for_recovery(&same_path).unwrap_err(),
        "tmp and src paths must be distinct"
    );
}

#[test]
fn test_recover_local_batch_rename_journals_edge_cases_and_cleanup() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();

    // Missing rename_journals directory returns a zero report.
    assert_eq!(
        recover_local_batch_rename_journals(&data_dir),
        RenameJournalRecoveryReport::default()
    );

    let journal_dir = data_dir.join(RENAME_JOURNAL_DIR_NAME);
    std::fs::create_dir_all(&journal_dir).unwrap();

    // Unrelated files and subdirectories inside rename_journals are ignored.
    std::fs::create_dir_all(journal_dir.join("batch_ignored.json")).unwrap();
    std::fs::write(journal_dir.join("notes.txt"), b"ignore").unwrap();
    std::fs::write(journal_dir.join("other_123.json"), b"{}").unwrap();

    // Malformed JSON journal increments errors and stays on disk.
    let bad_journal = journal_dir.join("batch_corrupt.json");
    std::fs::write(&bad_journal, b"{not valid json").unwrap();

    // Valid journal whose tmp file is already NotFound (committed prior to crash) is cleaned up.
    let already_done = write_local_rename_journal(
        &data_dir,
        &[StagedLocalRename {
            src: media_dir.join("ep01.mkv"),
            tmp: media_dir.join(".__sf_tmp_0123456789ab"),
            final_dst: media_dir.join("S01E01.mkv"),
            old_name: "ep01.mkv".into(),
            new_name: "S01E01.mkv".into(),
        }],
    )
    .unwrap();

    let report = recover_local_batch_rename_journals(&data_dir);
    assert_eq!(report.rolled_back, 0);
    assert_eq!(report.collisions, 0);
    assert_eq!(report.errors, 1);
    assert_eq!(report.journals_cleaned, 1);
    assert!(bad_journal.exists());
    assert!(!already_done.exists());

    // Removing a non-existent journal path is a silent no-op.
    remove_local_rename_journal(&already_done);
}
