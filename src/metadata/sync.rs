use crate::models::{MetaConflictPolicy, MetaLocalOnlyPolicy, SyncTask};
use anyhow::Result;
use md5::{Digest, Md5};
use std::path::{Path, PathBuf};

/// Phase 1 Truth-Table Decision for a single Metadata Path while its parent Media is ALIVE
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AliveMetaDecision {
    NoOp,
    DownloadFromCloud,
    OverwriteLocalFromCloud,
    UploadNewToCloud,
    UploadOverwriteToCloud,
    DeleteLocal,
}

/// State inputs for evaluating the Phase 1 Truth Table (`Cloud × Local`) for a single metadata file.
#[derive(Debug, Clone, Copy)]
pub struct AliveMetaInput {
    pub cloud_exists: bool,
    pub local_exists: bool,
    pub same_content: bool,
    pub cloud_mtime: i64,
    pub local_mtime: i64,
    pub cloud_explicitly_deleted_event: bool,
    pub allowed_for_upload: bool,
}

/// Evaluates the exhaustive 5-state Phase 1 Truth Table (`Cloud × Local`)
pub fn evaluate_alive_metadata(task: &SyncTask, input: AliveMetaInput) -> AliveMetaDecision {
    let AliveMetaInput {
        cloud_exists,
        local_exists,
        same_content,
        cloud_mtime,
        local_mtime,
        cloud_explicitly_deleted_event,
        allowed_for_upload,
    } = input;
    match (cloud_exists, local_exists) {
        // State 1: Cloud=No, Local=No
        (false, false) => AliveMetaDecision::NoOp,

        // State 2: Cloud=Yes, Local=No
        (true, false) => {
            if task.download_missing_meta {
                AliveMetaDecision::DownloadFromCloud
            } else {
                AliveMetaDecision::NoOp
            }
        }

        // State 3: Cloud=Yes, Local=Yes (Identical MD5 / Size)
        (true, true) if same_content => AliveMetaDecision::NoOp,

        // State 4: Cloud=Yes, Local=Yes (Different Content -> Conflict Policy B1..B4)
        (true, true) => match task.conflict_policy {
            MetaConflictPolicy::CloudOverwrite => AliveMetaDecision::OverwriteLocalFromCloud,
            MetaConflictPolicy::KeepLocal => AliveMetaDecision::NoOp,
            MetaConflictPolicy::LocalUpload => {
                if allowed_for_upload {
                    AliveMetaDecision::UploadOverwriteToCloud
                } else {
                    AliveMetaDecision::NoOp
                }
            }
            MetaConflictPolicy::NewerWins => {
                if local_mtime > cloud_mtime {
                    if allowed_for_upload {
                        AliveMetaDecision::UploadOverwriteToCloud
                    } else {
                        AliveMetaDecision::NoOp
                    }
                } else if cloud_mtime > local_mtime {
                    AliveMetaDecision::OverwriteLocalFromCloud
                } else {
                    AliveMetaDecision::NoOp
                }
            }
        },

        // State 5: Cloud=No, Local=Yes (Local-Only -> Policy C1..C4)
        (false, true) => match task.local_only_policy {
            MetaLocalOnlyPolicy::DeleteLocal => AliveMetaDecision::DeleteLocal,
            MetaLocalOnlyPolicy::KeepLocal => AliveMetaDecision::NoOp,
            MetaLocalOnlyPolicy::KeepUnlessCloudDeleted => {
                if cloud_explicitly_deleted_event {
                    AliveMetaDecision::DeleteLocal
                } else {
                    AliveMetaDecision::NoOp
                }
            }
            MetaLocalOnlyPolicy::UploadToCloud => {
                if cloud_explicitly_deleted_event {
                    // Never re-upload a file that the user just explicitly deleted in Cloud.
                    AliveMetaDecision::DeleteLocal
                } else if allowed_for_upload {
                    AliveMetaDecision::UploadNewToCloud
                } else {
                    AliveMetaDecision::NoOp
                }
            }
        },
    }
}

/// Cloud metadata candidate inputs for lazy local reconciliation when the cloud file is alive.
#[derive(Debug, Clone, Copy)]
pub struct CloudAliveMetaInput<'a> {
    pub local_path: &'a Path,
    pub cloud_size: i64,
    pub cloud_md5: &'a str,
    pub cloud_mtime: i64,
    pub allowed_for_upload: bool,
}

/// Lazily evaluates the alive-metadata truth table for an existing cloud metadata node.
///
/// Uses a single `std::fs::metadata` lookup per candidate, checks `MetaConflictPolicy`,
/// upload permissions, and modification timestamps before comparing content, and skips
/// `compute_file_md5` when the policy always returns `NoOp` or when non-negative byte sizes differ.
pub fn evaluate_cloud_alive_metadata(
    task: &SyncTask,
    input: CloudAliveMetaInput<'_>,
) -> AliveMetaDecision {
    let md = match std::fs::metadata(input.local_path) {
        Ok(md) => md,
        Err(_) => {
            return evaluate_alive_metadata(
                task,
                AliveMetaInput {
                    cloud_exists: true,
                    local_exists: false,
                    same_content: false,
                    cloud_mtime: input.cloud_mtime,
                    local_mtime: 0,
                    cloud_explicitly_deleted_event: false,
                    allowed_for_upload: input.allowed_for_upload,
                },
            );
        }
    };

    let local_mtime = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let diff_decision = evaluate_alive_metadata(
        task,
        AliveMetaInput {
            cloud_exists: true,
            local_exists: true,
            same_content: false,
            cloud_mtime: input.cloud_mtime,
            local_mtime,
            cloud_explicitly_deleted_event: false,
            allowed_for_upload: input.allowed_for_upload,
        },
    );
    if diff_decision == AliveMetaDecision::NoOp {
        return AliveMetaDecision::NoOp;
    }

    let same_content = if !input.cloud_md5.is_empty() {
        if input.cloud_size >= 0 && md.len() != input.cloud_size as u64 {
            false
        } else {
            compute_file_md5(input.local_path)
                .map(|m| m.eq_ignore_ascii_case(input.cloud_md5))
                .unwrap_or(false)
        }
    } else {
        input.cloud_size >= 0 && md.len() == input.cloud_size as u64
    };

    if same_content {
        AliveMetaDecision::NoOp
    } else {
        diff_decision
    }
}

#[cfg(test)]
fn md5_call_counts() -> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, usize>> {
    static COUNTS: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<PathBuf, usize>>,
    > = std::sync::OnceLock::new();
    COUNTS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

#[cfg(test)]
pub(crate) fn test_reset_md5_calls_for_path(path: &Path) {
    if let Ok(mut map) = md5_call_counts().lock() {
        map.remove(path);
    }
}

#[cfg(test)]
pub(crate) fn test_md5_calls_for_path(path: &Path) -> usize {
    md5_call_counts()
        .lock()
        .ok()
        .and_then(|map| map.get(path).copied())
        .unwrap_or(0)
}

pub fn compute_file_md5(path: &Path) -> Result<String> {
    #[cfg(test)]
    if let Ok(mut map) = md5_call_counts().lock() {
        *map.entry(path.to_path_buf()).or_insert(0) += 1;
    }
    use std::io::{BufReader, Read};
    let file = std::fs::File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut hasher = Md5::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Async wrapper around [`compute_file_md5`] that offloads streaming file I/O and MD5 hashing
/// onto Tokio's blocking thread pool.
pub async fn compute_file_md5_async(path: PathBuf) -> Result<String> {
    tokio::task::spawn_blocking(move || compute_file_md5(&path))
        .await
        .map_err(|e| anyhow::anyhow!("文件 MD5 异步计算任务异常: {}", e))?
}
