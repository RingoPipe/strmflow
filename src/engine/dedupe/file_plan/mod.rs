#![warn(clippy::too_many_lines)]

mod duplicates;
mod mismatch;
mod zero_byte;

pub(super) use duplicates::plan_duplicate_file_ops;
pub(super) use zero_byte::plan_standalone_zero_byte_ops;
