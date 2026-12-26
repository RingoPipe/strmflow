use super::super::types::{
    MediaCatalogEntryDetail, MergeableVersionCluster, RuleMatchCandidate, SeasonCatalogDetail,
    VersionProgressRow,
};
use crate::models::{
    MediaMigrationCompletionScope, MediaMigrationConnectorClusterPolicy, MediaMigrationGranularity,
    MediaMigrationRule, MediaMigrationVersionPolicy,
};
use std::collections::HashSet;

fn group_matches_preferred(
    release_group: &str,
    version_key: &str,
    preferred_groups: &[String],
) -> bool {
    preferred_groups.is_empty()
        || preferred_groups.iter().any(|g| {
            let gl = g.trim().to_ascii_lowercase();
            !gl.is_empty()
                && (release_group.to_ascii_lowercase().contains(&gl)
                    || version_key.to_ascii_lowercase().contains(&gl))
        })
}

fn version_matches_preferred_groups(v: &VersionProgressRow, preferred_groups: &[String]) -> bool {
    group_matches_preferred(&v.release_group, &v.version_key, preferred_groups)
}

fn cluster_matches_preferred_groups(
    cluster: &MergeableVersionCluster,
    preferred_groups: &[String],
) -> bool {
    preferred_groups.is_empty()
        || cluster
            .member_release_groups
            .iter()
            .zip(cluster.member_version_keys.iter())
            .any(|(rg, vk)| group_matches_preferred(rg, vk, preferred_groups))
}

fn complete_clusters_for_season(season: &SeasonCatalogDetail) -> Vec<&MergeableVersionCluster> {
    let target = season.expected_episodes as usize;
    if target == 0 {
        return Vec::new();
    }
    season
        .mergeable_clusters
        .iter()
        .filter(|c| {
            c.member_version_keys.len() >= 2
                && c.combined_episode_count >= target
                && !c.member_file_ids.is_empty()
        })
        .collect()
}

fn cluster_latest_modified_at(
    season: &SeasonCatalogDetail,
    cluster: &MergeableVersionCluster,
) -> i64 {
    let member_keys: HashSet<&str> = cluster
        .member_version_keys
        .iter()
        .map(String::as_str)
        .collect();
    season
        .versions
        .iter()
        .filter(|v| member_keys.contains(v.version_key.as_str()))
        .map(|v| v.latest_modified_at)
        .max()
        .unwrap_or(0)
}

fn season_matches_strict(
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
            let quiet_secs = i64::from(rule.quiet_days).saturating_mul(86_400);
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

/// Evaluates whether a season satisfies the rule's version policy.
/// Returns `None` if unmatched, `Some(None)` if matched without connector-cluster rescue,
/// or `Some(Some(cluster))` when matched via a complete connector-variant cluster.
fn evaluate_season_version_match<'a>(
    season: &'a SeasonCatalogDetail,
    rule: &MediaMigrationRule,
    now_ts: i64,
) -> Option<Option<&'a MergeableVersionCluster>> {
    if season_matches_strict(season, rule, now_ts) {
        return Some(None);
    }
    if rule.connector_cluster_policy == MediaMigrationConnectorClusterPolicy::Strict {
        return None;
    }
    let complete_clusters = complete_clusters_for_season(season);
    if complete_clusters.is_empty() {
        return None;
    }

    match rule.version_policy {
        MediaMigrationVersionPolicy::AllVersions => {
            let covered_keys: HashSet<&str> = complete_clusters
                .iter()
                .flat_map(|c| c.member_version_keys.iter().map(String::as_str))
                .collect();
            let rest_complete = season
                .versions
                .iter()
                .filter(|v| !covered_keys.contains(v.version_key.as_str()))
                .all(|v| v.complete);
            if rest_complete {
                Some(complete_clusters.first().copied())
            } else {
                None
            }
        }
        MediaMigrationVersionPolicy::PreferredGroups => complete_clusters
            .into_iter()
            .find(|c| cluster_matches_preferred_groups(c, &rule.preferred_groups))
            .map(Some),
        MediaMigrationVersionPolicy::AnyVersionQuietDays => {
            let quiet_secs = i64::from(rule.quiet_days).saturating_mul(86_400);
            let latest_mod = season
                .versions
                .iter()
                .map(|v| v.latest_modified_at)
                .max()
                .unwrap_or(0);
            let is_quiet = latest_mod == 0 || now_ts.saturating_sub(latest_mod) >= quiet_secs;
            if is_quiet {
                Some(complete_clusters.first().copied())
            } else {
                None
            }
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
            let quiet_secs = i64::from(rule.quiet_days).saturating_mul(86_400);
            v.latest_modified_at == 0 || now_ts.saturating_sub(v.latest_modified_at) >= quiet_secs
        }
    }
}

fn cluster_matches_version_granularity_policy(
    season: &SeasonCatalogDetail,
    cluster: &MergeableVersionCluster,
    rule: &MediaMigrationRule,
    now_ts: i64,
) -> bool {
    match rule.version_policy {
        MediaMigrationVersionPolicy::AllVersions => true,
        MediaMigrationVersionPolicy::PreferredGroups => {
            cluster_matches_preferred_groups(cluster, &rule.preferred_groups)
        }
        MediaMigrationVersionPolicy::AnyVersionQuietDays => {
            let quiet_secs = i64::from(rule.quiet_days).saturating_mul(86_400);
            let latest_mod = cluster_latest_modified_at(season, cluster);
            latest_mod == 0 || now_ts.saturating_sub(latest_mod) >= quiet_secs
        }
    }
}

fn apply_cluster_policy_fields(
    candidate: &mut RuleMatchCandidate,
    cluster: &MergeableVersionCluster,
    policy: MediaMigrationConnectorClusterPolicy,
) {
    candidate.has_connector_cluster = true;
    candidate.merge_source_groups = cluster.member_release_groups.clone();
    if candidate.file_ids.is_empty() {
        candidate.file_ids = cluster.member_file_ids.clone();
    }
    match policy {
        MediaMigrationConnectorClusterPolicy::FallbackApproval => {
            candidate.merge_target_group = cluster.suggested_release_group.clone();
            candidate.requires_approval = true;
            candidate.summary.push_str(&format!(
                " · 同源连接词拆分（待确认命名，建议 {}）",
                cluster.suggested_release_group
            ));
        }
        MediaMigrationConnectorClusterPolicy::AutoMerge => {
            candidate.merge_target_group = cluster.suggested_release_group.clone();
            candidate.requires_approval = false;
            candidate.summary.push_str(&format!(
                " · 自动规范合并为 {}",
                cluster.suggested_release_group
            ));
        }
        MediaMigrationConnectorClusterPolicy::MigrateAsIs => {
            candidate.merge_target_group.clear();
            candidate.requires_approval = false;
            candidate
                .summary
                .push_str(" · 同源连接词互补齐集（原样迁）");
        }
        MediaMigrationConnectorClusterPolicy::Strict => {}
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
    let mut rescued_cluster: Option<&MergeableVersionCluster> = None;
    for s in non_special {
        let Some(cluster_opt) = evaluate_season_version_match(s, rule, now_ts) else {
            return;
        };
        if rescued_cluster.is_none() {
            rescued_cluster = cluster_opt;
        }
    }

    let mut cand = RuleMatchCandidate {
        item_key: format!("series:{}", detail.card.folder_id),
        folder_id: detail.card.folder_id.clone(),
        title: detail.card.title.clone(),
        granularity: MediaMigrationGranularity::Series,
        season_number: None,
        season_folder_id: String::new(),
        season_folder_name: String::new(),
        version_key: String::new(),
        file_ids: Vec::new(),
        merge_target_group: String::new(),
        merge_source_groups: Vec::new(),
        has_connector_cluster: false,
        requires_approval: false,
        summary: format!(
            "整部完结（{} 季 / {} 集）",
            non_special.len(),
            detail.card.present_episodes
        ),
    };
    if let Some(cluster) = rescued_cluster {
        apply_cluster_policy_fields(&mut cand, cluster, rule.connector_cluster_policy);
    }
    out.push(cand);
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
        if !completion_ok {
            continue;
        }
        let Some(cluster_opt) = evaluate_season_version_match(s, rule, now_ts) else {
            continue;
        };
        let present = cluster_opt
            .map(|c| c.combined_episode_count)
            .unwrap_or_else(|| {
                s.versions
                    .iter()
                    .map(|v| v.present_count)
                    .max()
                    .unwrap_or(0)
            });
        let mut cand = RuleMatchCandidate {
            item_key: format!("season:{}:{}", detail.card.folder_id, s.season_number),
            folder_id: detail.card.folder_id.clone(),
            title: format!("{} · {}", detail.card.title, s.season_name),
            granularity: MediaMigrationGranularity::Season,
            season_number: Some(s.season_number),
            season_folder_id: s.folder_id.clone(),
            season_folder_name: s.folder_name.clone(),
            version_key: String::new(),
            file_ids: Vec::new(),
            merge_target_group: String::new(),
            merge_source_groups: Vec::new(),
            has_connector_cluster: false,
            requires_approval: false,
            summary: format!(
                "{} 完结（{}/{} 集，{} 个版本）",
                s.season_name,
                present,
                s.expected_episodes,
                s.versions.len()
            ),
        };
        if let Some(cluster) = cluster_opt {
            apply_cluster_policy_fields(&mut cand, cluster, rule.connector_cluster_policy);
        }
        out.push(cand);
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
        let mut emitted_keys: HashSet<String> = HashSet::new();
        for v in &s.versions {
            if !v.complete || v.file_ids.is_empty() {
                continue;
            }
            if version_matches_policy(v, rule, now_ts) {
                emitted_keys.insert(v.version_key.clone());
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
                    merge_target_group: String::new(),
                    merge_source_groups: Vec::new(),
                    has_connector_cluster: false,
                    requires_approval: false,
                    summary: format!(
                        "{} 单版本齐集（{}/{} 集）",
                        v.version_key, v.present_count, v.expected_count
                    ),
                });
            }
        }

        if rule.connector_cluster_policy != MediaMigrationConnectorClusterPolicy::Strict {
            for cluster in complete_clusters_for_season(s) {
                let any_member_already_emitted = cluster
                    .member_version_keys
                    .iter()
                    .any(|k| emitted_keys.contains(k));
                if any_member_already_emitted
                    || !cluster_matches_version_granularity_policy(s, cluster, rule, now_ts)
                {
                    continue;
                }
                let display_vkey = if cluster.quality.trim().is_empty() {
                    cluster.suggested_release_group.clone()
                } else {
                    format!("{} · {}", cluster.suggested_release_group, cluster.quality)
                };
                let mut cand = RuleMatchCandidate {
                    item_key: format!(
                        "version:{}:{}:cluster:{}",
                        detail.card.folder_id, s.season_number, cluster.cluster_id
                    ),
                    folder_id: detail.card.folder_id.clone(),
                    title: format!(
                        "{} · {} · {}",
                        detail.card.title, s.season_name, display_vkey
                    ),
                    granularity: MediaMigrationGranularity::Version,
                    season_number: Some(s.season_number),
                    season_folder_id: s.folder_id.clone(),
                    season_folder_name: s.folder_name.clone(),
                    version_key: display_vkey,
                    file_ids: cluster.member_file_ids.clone(),
                    merge_target_group: String::new(),
                    merge_source_groups: Vec::new(),
                    has_connector_cluster: false,
                    requires_approval: false,
                    summary: format!(
                        "同源版本合并齐集（{}/{} 集）",
                        cluster.combined_episode_count, s.expected_episodes
                    ),
                };
                apply_cluster_policy_fields(&mut cand, cluster, rule.connector_cluster_policy);
                out.push(cand);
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
