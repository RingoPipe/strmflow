use super::super::StagedLocalRename;
use super::types::{
    LocalRenameJournal, LocalRenameJournalEntry, RENAME_JOURNAL_DIR_NAME,
    RENAME_JOURNAL_FILE_PREFIX, RENAME_JOURNAL_FILE_SUFFIX,
};
use crate::path_utils::to_windows_io_path;
use anyhow::Result;
use std::path::{Path, PathBuf};

pub(in super::super) fn write_local_rename_journal(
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

pub(in super::super) fn remove_local_rename_journal(journal_path: &Path) {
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
