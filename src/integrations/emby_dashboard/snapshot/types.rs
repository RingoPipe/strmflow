use crate::models::{EmbyLibrarySummary, EmbyPosterItem};

pub(super) type TitlePosterEntry = (String, (String, Option<String>));
pub(super) type ServerSnapshot = (
    EmbyLibrarySummary,
    Vec<EmbyPosterItem>,
    Vec<TitlePosterEntry>,
);

pub(super) struct SingleServerSnapshot {
    pub(super) snapshot: ServerSnapshot,
    pub(super) complete: bool,
}
