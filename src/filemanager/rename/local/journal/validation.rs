use super::types::{LocalRenameJournalEntry, LOCAL_RENAME_TMP_PREFIX};
use crate::filemanager::security::is_protected_system_path;
use std::path::Path;

fn has_dot_or_parent_components(path: &Path) -> bool {
    path.components().any(|c| {
        matches!(
            c,
            std::path::Component::CurDir | std::path::Component::ParentDir
        )
    })
}

pub(in super::super) fn validate_journal_entry_for_recovery(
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
