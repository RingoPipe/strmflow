use super::StagedLocalRename;
use crate::filemanager::security::is_protected_system_path;
use crate::path_utils::{compact_temp_token, to_windows_io_path};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub(super) const RENAME_JOURNAL_DIR_NAME: &str = "rename_journals";
const RENAME_JOURNAL_FILE_PREFIX: &str = "batch_";
const RENAME_JOURNAL_FILE_SUFFIX: &str = ".json";
pub(super) const LOCAL_RENAME_TMP_PREFIX: &str = ".__sf_tmp_";

pub(super) fn compact_local_rename_tmp_name() -> String {
    format!("{}{}", LOCAL_RENAME_TMP_PREFIX, compact_temp_token())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct LocalRenameJournalEntry {
    pub(super) src: PathBuf,
    pub(super) tmp: PathBuf,
    pub(super) final_dst: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct LocalRenameJournal {
    pub(super) version: u32,
    pub(super) created_at: String,
    pub(super) entries: Vec<LocalRenameJournalEntry>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RenameJournalRecoveryReport {
    pub rolled_back: usize,
    pub collisions: usize,
    pub errors: usize,
    pub journals_cleaned: usize,
}

pub(super) fn write_local_rename_journal(
    data_dir: &Path,
    items: &[StagedLocalRename],
) -> Result<PathBuf> {
    let journal_path = data_dir.join(RENAME_JOURNAL_DIR_NAME).join(format!(
        "{}{}{}",
        RENAME_JOURNAL_FILE_PREFIX,
        uuid::Uuid::new_v4().simple(),
        RENAME_JOURNAL_FILE_SUFFIX
    ));
    let journal = LocalRenameJournal {
        version: 1,
        created_at: chrono::Utc::now().to_rfc3339(),
        entries: items
            .iter()
            .map(|item| LocalRenameJournalEntry {
                src: item.src.clone(),
                tmp: item.tmp.clone(),
                final_dst: item.final_dst.clone(),
            })
            .collect(),
    };
    let bytes = serde_json::to_vec(&journal)?;
    crate::path_utils::atomic_write_file_synced(&journal_path, &bytes)?;
    Ok(journal_path)
}

pub(super) fn remove_local_rename_journal(journal_path: &Path) {
    match std::fs::remove_file(to_windows_io_path(journal_path)) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            tracing::warn!(
                path = %journal_path.display(),
                error = %err,
                "Failed to remove completed local batch-rename journal"
            );
        }
    }
}

fn has_dot_or_parent_components(path: &Path) -> bool {
    path.components().any(|c| {
        matches!(
            c,
            std::path::Component::CurDir | std::path::Component::ParentDir
        )
    })
}

fn validate_journal_entry_for_recovery(
    item: &LocalRenameJournalEntry,
) -> std::result::Result<(), &'static str> {
    if has_dot_or_parent_components(&item.tmp) || has_dot_or_parent_components(&item.src) {
        return Err("path contains relative dot or parent traversal components");
    }
    let tmp_name = item.tmp.file_name().ok_or("missing tmp filename")?;
    if !tmp_name
        .to_string_lossy()
        .starts_with(LOCAL_RENAME_TMP_PREFIX)
    {
        return Err("tmp filename does not start with .__sf_tmp_");
    }
    if item.src.file_name().is_none() {
        return Err("missing src filename");
    }
    let tmp_parent = item
        .tmp
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or("missing tmp parent directory")?;
    let src_parent = item
        .src
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or("missing src parent directory")?;
    if tmp_parent != src_parent {
        return Err("tmp and src do not share the exact same parent directory");
    }
    if is_protected_system_path(&item.tmp) || is_protected_system_path(&item.src) {
        return Err("entry targets a protected system path");
    }
    Ok(())
}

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
