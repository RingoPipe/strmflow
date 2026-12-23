use crate::path_utils::compact_temp_token;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub(in super::super) const RENAME_JOURNAL_DIR_NAME: &str = "rename_journals";
pub(super) const RENAME_JOURNAL_FILE_PREFIX: &str = "batch_";
pub(super) const RENAME_JOURNAL_FILE_SUFFIX: &str = ".json";
pub(in super::super) const LOCAL_RENAME_TMP_PREFIX: &str = ".__sf_tmp_";

pub(in super::super) fn compact_local_rename_tmp_name() -> String {
    format!("{}{}", LOCAL_RENAME_TMP_PREFIX, compact_temp_token())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(in super::super) struct LocalRenameJournalEntry {
    pub(in super::super) src: PathBuf,
    pub(in super::super) tmp: PathBuf,
    pub(in super::super) final_dst: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(in super::super) struct LocalRenameJournal {
    pub(in super::super) version: u32,
    pub(in super::super) created_at: String,
    pub(in super::super) entries: Vec<LocalRenameJournalEntry>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RenameJournalRecoveryReport {
    pub rolled_back: usize,
    pub collisions: usize,
    pub errors: usize,
    pub journals_cleaned: usize,
}
