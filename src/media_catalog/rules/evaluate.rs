use super::super::types::{
    MediaCatalogEntryDetail, RuleMatchCandidate, SeasonCatalogDetail, VersionProgressRow,
};
use crate::models::{
    MediaMigrationCompletionScope, MediaMigrationGranularity, MediaMigrationRule,
    MediaMigrationVersionPolicy,
};

fn version_matches_preferred_groups(v: &VersionProgressRow, preferred_groups: &[String]) -> bool {
    preferred_groups.is_empty()
        || preferred_groups.iter().any(|g| {
            let gl = g.trim().to_ascii_lowercase();
            !gl.is_empty()
                && (v.release_group.to_ascii_lowercase().contains(&gl)
                    || v.version_key.to_ascii_lowercase().contains(&gl))
        })
}

fn season_matches_version_policy(
    season: &SeasonCatalogDetail,
    rule: &MediaMigrationRule,
    now_ts: i64,
) -> bool {
    if season.versions.is_empty() {
        return false;
    }
    match rule.version_policy {
        MediaMigrationVersionPolicy::AllVersions => season.versions.iter().all(|v| v.complete),
        MediaMigrationVersionPolicy::PreferredGroups => {
            if rule.preferred_groups.is_empty() {
                return season.versions.iter().any(|v| v.complete);
            }
            season
                .versions
                .iter()
                .any(|v| v.complete && version_matches_preferred_groups(v, &rule.preferred_groups))
        }
        MediaMigrationVersionPolicy::AnyVersionQuietDays => {
            let quiet_secs = i64::from(rule.quiet_days) * 86_400;
            let latest_mod = season
                .versions
                .iter()
                .map(|v| v.latest_modified_at)
                .max()
                .unwrap_or(0);
            let is_quiet = latest_mod == 0 || now_ts.saturating_sub(latest_mod) >= quiet_secs;
            is_quiet && season.versions.iter().any(|v| v.complete)
        }
    }
}

fn version_matches_policy(v: &VersionProgressRow, rule: &MediaMigrationRule, now_ts: i64) -> bool {
    match rule.version_policy {
        MediaMigrationVersionPolicy::AllVersions => true,
        MediaMigrationVersionPolicy::PreferredGroups => {
            version_matches_preferred_groups(v, &rule.preferred_groups)
        }
        MediaMigrationVersionPolicy::AnyVersionQuietDays => {
            let quiet_secs = i64::from(rule.quiet_days) * 86_400;
            v.latest_modified_at == 0 || now_ts.saturating_sub(v.latest_modified_at) >= quiet_secs
        }
    }
}

fn evaluate_series_candidates(
    detail: &MediaCatalogEntryDetail,
    non_special: &[&SeasonCatalogDetail],
    rule: &MediaMigrationRule,
    now_ts: i64,
    out: &mut Vec<RuleMatchCandidate>,
) {
    let completion_ok = match rule.completion_scope {
        MediaMigrationCompletionScope::SeriesEnded => detail.card.series_ended,
        MediaMigrationCompletionScope::SeasonEnded => non_special.iter().all(|s| s.season_ended),
    };
    if !completion_ok {
        return;
    }
    let version_ok = non_special
        .iter()
        .all(|s| season_matches_version_policy(s, rule, now_ts));
    if version_ok {
        out.push(RuleMatchCandidate {
            item_key: format!("series:{}", detail.card.folder_id),
            folder_id: detail.card.folder_id.clone(),
            title: detail.card.title.clone(),
            granularity: MediaMigrationGranularity::Series,
            season_number: None,
            season_folder_id: String::new(),
            season_folder_name: String::new(),
            version_key: String::new(),
            file_ids: Vec::new(),
            summary: format!(
                "整部完结（{} 季 / {} 集）",
                non_special.len(),
                detail.card.present_episodes
            ),
        });
    }
}

fn evaluate_season_candidates(
    detail: &MediaCatalogEntryDetail,
    non_special: &[&SeasonCatalogDetail],
    rule: &MediaMigrationRule,
    now_ts: i64,
    out: &mut Vec<RuleMatchCandidate>,
) {
    for s in non_special {
        if s.folder_id.is_empty() {
            continue;
        }
        let completion_ok = match rule.completion_scope {
            MediaMigrationCompletionScope::SeriesEnded => {
                detail.card.series_ended && s.season_ended
            }
            MediaMigrationCompletionScope::SeasonEnded => s.season_ended,
        };
        if completion_ok && season_matches_version_policy(s, rule, now_ts) {
            out.push(RuleMatchCandidate {
                item_key: format!("season:{}:{}", detail.card.folder_id, s.season_number),
                folder_id: detail.card.folder_id.clone(),
                title: format!("{} · {}", detail.card.title, s.season_name),
                granularity: MediaMigrationGranularity::Season,
                season_number: Some(s.season_number),
                season_folder_id: s.folder_id.clone(),
                season_folder_name: s.folder_name.clone(),
                version_key: String::new(),
                file_ids: Vec::new(),
                summary: format!(
                    "{} 完结（{}/{} 集，{} 个版本）",
                    s.season_name,
                    s.versions
                        .iter()
                        .map(|v| v.present_count)
                        .max()
                        .unwrap_or(0),
                    s.expected_episodes,
                    s.versions.len()
                ),
            });
        }
    }
}

fn evaluate_version_candidates(
    detail: &MediaCatalogEntryDetail,
    non_special: &[&SeasonCatalogDetail],
    rule: &MediaMigrationRule,
    now_ts: i64,
    out: &mut Vec<RuleMatchCandidate>,
) {
    for s in non_special {
        let completion_ok = match rule.completion_scope {
            MediaMigrationCompletionScope::SeriesEnded => {
                detail.card.series_ended && s.season_ended
            }
            MediaMigrationCompletionScope::SeasonEnded => s.season_ended,
        };
        if !completion_ok {
            continue;
        }
        for v in &s.versions {
            if !v.complete || v.file_ids.is_empty() {
                continue;
            }
            if version_matches_policy(v, rule, now_ts) {
                out.push(RuleMatchCandidate {
                    item_key: format!(
                        "version:{}:{}:{}",
                        detail.card.folder_id, s.season_number, v.version_key
                    ),
                    folder_id: detail.card.folder_id.clone(),
                    title: format!(
                        "{} · {} · {}",
                        detail.card.title, s.season_name, v.version_key
                    ),
                    granularity: MediaMigrationGranularity::Version,
                    season_number: Some(s.season_number),
                    season_folder_id: s.folder_id.clone(),
                    season_folder_name: s.folder_name.clone(),
                    version_key: v.version_key.clone(),
                    file_ids: v.file_ids.clone(),
                    summary: format!(
                        "{} 单版本齐集（{}/{} 集）",
                        v.version_key, v.present_count, v.expected_count
                    ),
                });
            }
        }
    }
}

pub(in crate::media_catalog) fn evaluate_entry_against_rule(
    detail: &MediaCatalogEntryDetail,
    rule: &MediaMigrationRule,
    now_ts: i64,
) -> Vec<RuleMatchCandidate> {
    let mut out = Vec::new();
    let non_special: Vec<&SeasonCatalogDetail> = detail
        .seasons
        .iter()
        .filter(|s| s.season_number > 0)
        .collect();
    if non_special.is_empty() {
        return out;
    }

    match rule.granularity {
        MediaMigrationGranularity::Series => {
            evaluate_series_candidates(detail, &non_special, rule, now_ts, &mut out);
        }
        MediaMigrationGranularity::Season => {
            evaluate_season_candidates(detail, &non_special, rule, now_ts, &mut out);
        }
        MediaMigrationGranularity::Version => {
            evaluate_version_candidates(detail, &non_special, rule, now_ts, &mut out);
        }
    }
    out
}
