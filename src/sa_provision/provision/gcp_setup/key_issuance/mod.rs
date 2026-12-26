mod account;
mod chunk;
mod persist;
mod retry;

pub(super) use self::chunk::KeyIssuanceState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChunkKeyOutcome {
    Completed,
    DbWriteFailed,
}
