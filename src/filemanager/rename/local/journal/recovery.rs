use super::io::remove_local_rename_journal;
use super::types::{
    LocalRenameJournal, LocalRenameJournalEntry, RenameJournalRecoveryReport,
    RENAME_JOURNAL_DIR_NAME, RENAME_JOURNAL_FILE_PREFIX, RENAME_JOURNAL_FILE_SUFFIX,
};
use super::validation::validate_journal_entry_for_recovery;
use crate::path_utils::to_windows_io_path;
use std::path::Path;

fn recover_journal_entry(
    journal_path: &Path,
    item: &LocalRenameJournalEntry,
    report: &mut RenameJournalRecoveryReport,
) -> bool {
    if let Err(reason) = validate_journal_entry_for_recovery(item) {
        tracing::warn!(
            journal = %journal_path.display(),
            tmp = %item.tmp.display(),
            src = %item.src.display(),
            reason,
            "Rejecting invalid local batch-rename journal entry on startup"
        );
        report.errors += 1;
        return false;
    }
    match std::fs::symlink_metadata(to_windows_io_path(&item.tmp)) {
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return true,
        Err(err) => {
            tracing::warn!(
                tmp = %item.tmp.display(),
                error = %err,
                "Failed to inspect batch-rename temp entry on startup"
            );
            report.errors += 1;
            return false;
        }
    }
    match std::fs::symlink_metadata(to_windows_io_path(&item.src)) {
        Ok(_) => {
            tracing::warn!(
                tmp = %item.tmp.display(),
                src = %item.src.display(),
                "Skipping batch-rename journal rollback because source path already exists"
            );
            report.collisions += 1;
            return false;
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            tracing::warn!(
                tmp = %item.tmp.display(),
                src = %item.src.display(),
                error = %err,
                "Skipping batch-rename journal rollback because source path metadata check failed"
            );
            report.errors += 1;
            return false;
        }
    }
    match std::fs::rename(to_windows_io_path(&item.tmp), to_windows_io_path(&item.src)) {
        Ok(()) => {
            tracing::info!(
                tmp = %item.tmp.display(),
                src = %item.src.display(),
                "Rolled back stranded local batch-rename temp file on startup"
            );
            report.rolled_back += 1;
            true
        }
        Err(err) => {
            tracing::warn!(
                tmp = %item.tmp.display(),
                src = %item.src.display(),
                error = %err,
                "Failed to roll back stranded local batch-rename temp file on startup"
            );
            report.errors += 1;
            false
        }
    }
}

/// Best-effort startup rollback replay for stranded `.__sf_tmp_*` batch-rename entries.
/// Renames `tmp` back to `src` only after validating entry invariants and confirming `tmp`
/// exists while `src` is specifically `NotFound`, never deleting user files or `.__sf_tmp_*`
/// entries on collision or error.
pub fn recover_local_batch_rename_journals(data_dir: &Path) -> RenameJournalRecoveryReport {
    let mut report = RenameJournalRecoveryReport::default();
    let journal_dir = data_dir.join(RENAME_JOURNAL_DIR_NAME);
    let rd = match std::fs::read_dir(to_windows_io_path(&journal_dir)) {
        Ok(rd) => rd,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return report,
        Err(err) => {
            tracing::warn!(
                path = %journal_dir.display(),
                error = %err,
                "Failed to read local batch-rename journal directory on startup"
            );
            report.errors += 1;
            return report;
        }
    };

    for entry in rd.flatten() {
        if !entry.file_type().is_ok_and(|ft| ft.is_file()) {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !name_str.starts_with(RENAME_JOURNAL_FILE_PREFIX)
            || !name_str.ends_with(RENAME_JOURNAL_FILE_SUFFIX)
        {
            continue;
        }
        let journal_path = entry.path();
        let raw = match std::fs::read(to_windows_io_path(&journal_path)) {
            Ok(bytes) => bytes,
            Err(err) => {
                tracing::warn!(
                    path = %journal_path.display(),
                    error = %err,
                    "Failed to read local batch-rename journal on startup"
                );
                report.errors += 1;
                continue;
            }
        };
        let journal: LocalRenameJournal = match serde_json::from_slice(&raw) {
            Ok(parsed) => parsed,
            Err(err) => {
                tracing::warn!(
                    path = %journal_path.display(),
                    error = %err,
                    "Failed to parse local batch-rename journal on startup"
                );
                report.errors += 1;
                continue;
            }
        };

        let mut all_resolved = true;
        for item in &journal.entries {
            if !recover_journal_entry(&journal_path, item, &mut report) {
                all_resolved = false;
            }
        }

        if all_resolved {
            remove_local_rename_journal(&journal_path);
            report.journals_cleaned += 1;
        }
    }

    report
}
