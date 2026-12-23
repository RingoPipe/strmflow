mod collapse;
mod deep_refresh;
mod downstream;
mod protected;

#[cfg(test)]
mod tests;

const BULK_CREATE_COLLAPSE_THRESHOLD: usize = 3;

pub use deep_refresh::optimize_deep_refresh_paths;
pub use downstream::optimize_downstream_events;
