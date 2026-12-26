#![warn(clippy::too_many_lines)]

mod blocking;
mod config;
mod guards;
mod reader_pool;

pub(super) use config::{open_reader_connections, open_writer_connection, READER_POOL_SIZE};
pub(super) use guards::{ActiveReaderGuard, ReadConnGuard, ReadConnSource};
pub(super) use reader_pool::ReaderPool;

#[cfg(test)]
mod tests;
