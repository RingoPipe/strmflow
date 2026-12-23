mod account;
mod chunk;
mod persist;
mod retry;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChunkKeyOutcome {
    Completed,
    DbWriteFailed,
}
