mod events;
mod matching;
mod sync;
mod targets;

#[cfg(test)]
pub(in crate::integrations) use events::spawn_deferred_subtitle_recheck;
pub(super) use events::sync_external_subtitles_for_events;
#[cfg(test)]
pub(super) use matching::find_paired_strm_paths_for_subtitle;
pub(super) use matching::is_external_subtitle_path;
pub(super) use sync::run_strm_assistant_subtitle_batch;
#[cfg(test)]
pub(super) use targets::parse_emby_video_target;
pub(super) use targets::resolve_video_targets_for_emby_path;
