#![warn(clippy::too_many_lines)]

mod ast;
mod cache;
mod compiler;
mod matcher;
mod summary;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

pub use matcher::{parse_media_specs_with_templates, MpTemplateParseResult};
pub use summary::build_activity_release_summary;
