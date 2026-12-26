mod cache;
mod client;
mod parse;
mod recognize;

#[cfg(test)]
mod tests;

pub(super) use cache::{
    CachedMoviePilotRecognize, MoviePilotRecognizeKey, MAX_CONCURRENT_MOVIEPILOT_RECOGNIZE,
};
pub(super) use client::fetch_rename_formats;
pub use client::MoviePilotTestResult;
pub(crate) use recognize::recognize_media_fallback;
