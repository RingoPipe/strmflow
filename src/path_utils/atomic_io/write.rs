use super::temp::sync_parent_dir;
use super::{non_empty_parent, replace_file_atomically, unique_sibling_tmp_path};
use crate::path_utils::perms::{create_dir_all_inheriting_perms, sync_file_perms_from_parent};
use crate::path_utils::windows_io::to_windows_io_path;
use anyhow::Result;
use std::io::Write;
use std::path::Path;

fn atomic_write_file_inner(dst: &Path, bytes: &[u8], sync: bool) -> Result<()> {
    let parent_dir = non_empty_parent(dst);
    if let Some(p) = parent_dir {
        create_dir_all_inheriting_perms(p)?;
    }
    let tmp_path = unique_sibling_tmp_path(dst);
    let io_tmp = to_windows_io_path(&tmp_path);
    let res = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(io_tmp.as_ref())?;
        file.write_all(bytes)?;
        file.flush()?;
        if sync {
            file.sync_all()?;
        }
        if let Some(p) = parent_dir {
            sync_file_perms_from_parent(&file, p);
        }
        drop(file);
        replace_file_atomically(&tmp_path, dst)?;
        if sync {
            sync_parent_dir(dst);
        }
        Ok(())
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(io_tmp.as_ref());
    }
    res?;
    Ok(())
}

pub fn atomic_write_file(dst: &Path, bytes: &[u8]) -> Result<()> {
    atomic_write_file_inner(dst, bytes, false)
}

/// Atomically writes `bytes` to `dst` via a freshly created sibling temp file, fsyncing the
/// file (and parent directory on Unix) before/after rename for crash-recovery durability.
pub fn atomic_write_file_synced(dst: &Path, bytes: &[u8]) -> Result<()> {
    atomic_write_file_inner(dst, bytes, true)
}
