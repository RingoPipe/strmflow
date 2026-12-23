mod candidates;
mod guard;
mod reader;

pub(crate) use guard::read_local_cover_with_guard;
pub(in super::super) use reader::try_read_local_cover_bytes;
