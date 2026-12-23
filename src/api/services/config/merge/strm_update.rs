use super::merge_field;
use crate::api::config::target_origin_matches;
use crate::models::{AppConfig, StrmDefaultsConfig, UpdateConfig};

pub(super) fn merge_strm_defaults_and_update_diff(
    live: &mut AppConfig,
    prep_strm_defaults: StrmDefaultsConfig,
    prep_update: UpdateConfig,
    existing: &AppConfig,
    raw_strm_defaults: &StrmDefaultsConfig,
    raw_update: &UpdateConfig,
) {
    merge_field(
        &mut live.strm_defaults.default_strm_output_root,
        prep_strm_defaults.default_strm_output_root,
        &existing.strm_defaults.default_strm_output_root,
    );
    merge_field(
        &mut live.strm_defaults.default_strm_mode,
        prep_strm_defaults.default_strm_mode,
        &existing.strm_defaults.default_strm_mode,
    );
    merge_field(
        &mut live.strm_defaults.default_cloud_link_type,
        prep_strm_defaults.default_cloud_link_type,
        &existing.strm_defaults.default_cloud_link_type,
    );
    merge_field(
        &mut live.strm_defaults.default_cloud_base_url,
        prep_strm_defaults.default_cloud_base_url,
        &existing.strm_defaults.default_cloud_base_url,
    );
    merge_field(
        &mut live.strm_defaults.default_cloud_url_suffix,
        prep_strm_defaults.default_cloud_url_suffix,
        &existing.strm_defaults.default_cloud_url_suffix,
    );
    merge_field(
        &mut live.strm_defaults.default_strm_exts,
        prep_strm_defaults.default_strm_exts,
        &existing.strm_defaults.default_strm_exts,
    );
    merge_field(
        &mut live.strm_defaults.default_meta_exts,
        prep_strm_defaults.default_meta_exts,
        &existing.strm_defaults.default_meta_exts,
    );
    merge_field(
        &mut live.strm_defaults.default_upload_whitelist,
        prep_strm_defaults.default_upload_whitelist,
        &existing.strm_defaults.default_upload_whitelist,
    );
    merge_field(
        &mut live.strm_defaults.default_exclude_keywords,
        prep_strm_defaults.default_exclude_keywords,
        &existing.strm_defaults.default_exclude_keywords,
    );
    merge_field(
        &mut live.strm_defaults.default_min_video_size_mb,
        prep_strm_defaults.default_min_video_size_mb,
        &existing.strm_defaults.default_min_video_size_mb,
    );
    merge_field(
        &mut live.strm_defaults.default_max_meta_size_mb,
        prep_strm_defaults.default_max_meta_size_mb,
        &existing.strm_defaults.default_max_meta_size_mb,
    );
    merge_field(
        &mut live.strm_defaults.default_oversized_meta_approval_enabled,
        prep_strm_defaults.default_oversized_meta_approval_enabled,
        &existing
            .strm_defaults
            .default_oversized_meta_approval_enabled,
    );
    merge_field(
        &mut live.strm_defaults.default_circuit_breaker_enabled,
        prep_strm_defaults.default_circuit_breaker_enabled,
        &existing.strm_defaults.default_circuit_breaker_enabled,
    );
    merge_field(
        &mut live.strm_defaults.auto_migrate_cross_task_moves,
        prep_strm_defaults.auto_migrate_cross_task_moves,
        &existing.strm_defaults.auto_migrate_cross_task_moves,
    );
    merge_field(
        &mut live.strm_defaults.cross_task_move_conflict_policy,
        prep_strm_defaults.cross_task_move_conflict_policy,
        &existing.strm_defaults.cross_task_move_conflict_policy,
    );
    merge_field(
        &mut live.strm_defaults.cross_drive_stash_ttl_minutes,
        prep_strm_defaults.cross_drive_stash_ttl_minutes,
        &existing.strm_defaults.cross_drive_stash_ttl_minutes,
    );
    merge_field(
        &mut live.strm_defaults.tmdb_use_google_proxy,
        prep_strm_defaults.tmdb_use_google_proxy,
        &existing.strm_defaults.tmdb_use_google_proxy,
    );
    merge_field(
        &mut live.strm_defaults.enable_bangumi_fallback,
        prep_strm_defaults.enable_bangumi_fallback,
        &existing.strm_defaults.enable_bangumi_fallback,
    );
    if raw_strm_defaults.clear_tmdb_api_key {
        live.strm_defaults.tmdb_api_key.clear();
    } else if !raw_strm_defaults.tmdb_api_key.trim().is_empty()
        && prep_strm_defaults.tmdb_api_key != existing.strm_defaults.tmdb_api_key
    {
        live.strm_defaults.tmdb_api_key = raw_strm_defaults.tmdb_api_key.clone();
    }
    live.strm_defaults.clear_tmdb_api_key = false;

    let prev_live_wt_url = live.update.watchtower_url.clone();
    let wt_url_changed = prep_update.watchtower_url != existing.update.watchtower_url;
    merge_field(
        &mut live.update.channel,
        prep_update.channel,
        &existing.update.channel,
    );
    merge_field(
        &mut live.update.auto_check_enabled,
        prep_update.auto_check_enabled,
        &existing.update.auto_check_enabled,
    );
    merge_field(
        &mut live.update.check_interval_hours,
        prep_update.check_interval_hours,
        &existing.update.check_interval_hours,
    );
    merge_field(
        &mut live.update.auto_update_enabled,
        prep_update.auto_update_enabled,
        &existing.update.auto_update_enabled,
    );
    merge_field(
        &mut live.update.notify_on_new_version,
        prep_update.notify_on_new_version,
        &existing.update.notify_on_new_version,
    );
    if wt_url_changed {
        live.update.watchtower_url = prep_update.watchtower_url;
    }
    let wt_origin_changed =
        wt_url_changed && !target_origin_matches(&live.update.watchtower_url, &prev_live_wt_url);
    if raw_update.clear_watchtower_token {
        live.update.watchtower_token.clear();
    } else if !raw_update.watchtower_token.trim().is_empty()
        && (prep_update.watchtower_token != existing.update.watchtower_token || wt_origin_changed)
    {
        live.update.watchtower_token = raw_update.watchtower_token.clone();
    } else if wt_origin_changed {
        live.update.watchtower_token.clear();
    }
    live.update.clear_watchtower_token = false;
}
