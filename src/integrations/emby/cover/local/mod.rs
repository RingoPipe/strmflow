mod candidates;
mod guard;
mod reader;

pub(in super::super) use guard::read_local_cover_with_guard;
pub(in super::super) use reader::try_read_local_cover_bytes;
