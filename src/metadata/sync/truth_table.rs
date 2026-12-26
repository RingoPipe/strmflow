use crate::models::{MetaConflictPolicy, MetaLocalOnlyPolicy, SyncTask};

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
#[must_use]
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
            MetaConflictPolicy::NewerWins => match local_mtime.cmp(&cloud_mtime) {
                std::cmp::Ordering::Greater => {
                    if allowed_for_upload {
                        AliveMetaDecision::UploadOverwriteToCloud
                    } else {
                        AliveMetaDecision::NoOp
                    }
                }
                std::cmp::Ordering::Less => AliveMetaDecision::OverwriteLocalFromCloud,
                std::cmp::Ordering::Equal => AliveMetaDecision::NoOp,
            },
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
