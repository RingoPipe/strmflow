mod assembly;
mod cached;
mod enrich;
mod season;
mod selection;

#[cfg(test)]
pub(super) use assembly::{
    assemble_catalog_card, build_catalog_poster_url, build_movie_version_rows,
    resolve_entry_overview, CardAssemblyContext,
};
pub(super) use cached::build_card_from_cached_meta;
pub(super) use enrich::enrich_scanned_entry;
pub(super) use season::today_ymd;
#[cfg(test)]
pub(super) use season::{build_season_detail, resolve_non_default_season_episodes};
#[cfg(test)]
pub(super) use selection::{
    is_likely_anime, select_best_tmdb_grouping, tmdb_default_seasons_fit, SelectedGrouping,
};
