#![warn(clippy::too_many_lines)]

mod language;
mod path;
mod release_group;
mod specs;
mod types;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

pub(crate) use language::extract_language_from_text;
pub use path::parse_media_title_and_episode;
pub(super) use path::{contains_season_episode_token, strip_known_media_extension};
pub(crate) use release_group::is_non_group_token;
pub use specs::parse_media_specs;
pub(crate) use specs::parse_specs_from_text;
pub use types::{
    DashboardMediaResp, EmbyLibraryBrief, EmbyLibrarySummary, EmbyPosterItem, MediaActivityRecord,
    ParsedMediaSpecs,
};
