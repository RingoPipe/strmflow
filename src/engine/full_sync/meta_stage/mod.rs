mod batch;
mod file_move;
mod paired_gc;
mod stage_dir;

pub(in crate::engine) use batch::StagedMetaDownloadBatch;
pub(super) use batch::StagedMetaMove;
pub(super) use file_move::{move_staged_file, StagedMoveOutcome};
pub(super) use paired_gc::is_doomed_by_paired_strm_gc;
pub(super) use stage_dir::compact_meta_stage_dir_name;
#[cfg(all(test, windows))]
pub(super) use stage_dir::remove_stage_dir_with_retry;
pub(in crate::engine) use stage_dir::{StageDirGuard, META_STAGE_DIR_PREFIX};
