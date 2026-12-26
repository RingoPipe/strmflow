use super::super::types::{EpisodeCellState, MergeableVersionCluster, VersionProgressRow};
use std::collections::{BTreeMap, BTreeSet, HashSet};

fn is_connector_char(ch: char) -> bool {
    matches!(ch, '&' | '@' | '+' | '×' | '＆' | '、' | '/')
}

pub(in crate::media_catalog) fn normalize_joint_group_tokens(group: &str) -> Vec<String> {
    let mut tokens: Vec<String> = group
        .split(is_connector_char)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    tokens.sort();
    tokens.dedup();
    tokens
}

pub(in crate::media_catalog) fn detect_mergeable_clusters(
    season_number: u32,
    versions: &[VersionProgressRow],
) -> Vec<MergeableVersionCluster> {
    let mut buckets: BTreeMap<(String, Vec<String>), Vec<&VersionProgressRow>> = BTreeMap::new();
    for v in versions {
        let g = v.release_group.trim();
        if g.is_empty() || g == "未标注制作组" {
            continue;
        }
        let tokens = normalize_joint_group_tokens(g);
        if tokens.len() < 2 {
            continue;
        }
        buckets
            .entry((v.quality.trim().to_ascii_lowercase(), tokens))
            .or_default()
            .push(v);
    }

    let mut out = Vec::new();
    for ((quality_key, tokens), members) in buckets {
        let distinct_groups: BTreeSet<&str> =
            members.iter().map(|m| m.release_group.trim()).collect();
        if distinct_groups.len() < 2 {
            continue;
        }
        let mut seen_eps: HashSet<u32> = HashSet::new();
        let mut seen_file_ids: HashSet<&str> = HashSet::new();
        let mut overlap = 0usize;
        let mut member_file_ids = Vec::new();
        for m in &members {
            for fid in &m.file_ids {
                if !fid.is_empty() && seen_file_ids.insert(fid.as_str()) {
                    member_file_ids.push(fid.clone());
                }
            }
            for cell in &m.cells {
                if cell.state == EpisodeCellState::Present && !seen_eps.insert(cell.episode) {
                    overlap += 1;
                }
            }
        }
        let suggested = members
            .iter()
            .max_by(|a, b| {
                a.present_count
                    .cmp(&b.present_count)
                    .then_with(|| b.release_group.cmp(&a.release_group))
            })
            .map(|m| m.release_group.clone())
            .unwrap_or_default();

        out.push(MergeableVersionCluster {
            cluster_id: format!("s{}:{}:{}", season_number, quality_key, tokens.join("+")),
            season_number,
            quality: members
                .first()
                .map(|m| m.quality.clone())
                .unwrap_or_default(),
            member_version_keys: members.iter().map(|m| m.version_key.clone()).collect(),
            member_release_groups: members.iter().map(|m| m.release_group.clone()).collect(),
            member_file_ids,
            is_complementary: overlap == 0,
            combined_episode_count: seen_eps.len(),
            suggested_release_group: suggested,
        });
    }
    out
}
