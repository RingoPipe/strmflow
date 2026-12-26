mod client;
mod cover;
mod search;
mod subject;

#[cfg(test)]
mod tests;

pub use cover::fetch_bangumi_cover_bytes;
pub use search::search_anime_cached;
pub use subject::fetch_subject_and_episodes_cached;
