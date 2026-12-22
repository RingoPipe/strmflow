use crate::integrations::notify_queue::format_episode_set;
use regex::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

pub(super) struct GroupedEpisodeInfo {
    pub(super) season: u32,
    pub(super) episodes: Vec<u32>,
    pub(super) label: String,
}

pub(super) fn extract_grouped_episode_count(title: &str) -> Option<usize> {
    static COUNT_RE: OnceLock<Regex> = OnceLock::new();
    let re = COUNT_RE.get_or_init(|| {
        Regex::new(r"(?i)\b(\d{1,3})\s+new\s+episodes?\b").expect("valid episode count regex")
    });
    re.captures(title)
        .and_then(|caps| caps[1].parse::<usize>().ok())
        .filter(|&n| n > 0)
}

pub(super) fn extract_grouped_episode_info(
    text: &str,
    expected_count: Option<usize>,
) -> Option<GroupedEpisodeInfo> {
    static EP_RE: OnceLock<Regex> = OnceLock::new();
    let re = EP_RE.get_or_init(|| {
        Regex::new(
            r"(?i)\bS(\d{1,2})\s*,?\s*(?:E|Ep\.?\s*)(\d{1,4})(?:\s*[-~]\s*(?:E|Ep\.?\s*)?(\d{1,4}))?\b",
        )
        .expect("valid episode regex")
    });
    let mut season: Option<u32> = None;
    let mut episodes = BTreeSet::new();
    for caps in re.captures_iter(text) {
        let Ok(s) = caps[1].parse::<u32>() else {
            continue;
        };
        let Ok(e1) = caps[2].parse::<u32>() else {
            continue;
        };
        let e2 = caps
            .get(3)
            .and_then(|m| m.as_str().parse::<u32>().ok())
            .unwrap_or(e1);
        match season {
            None => season = Some(s),
            Some(prev) if prev != s => continue,
            Some(_) => {}
        }
        let hi = e2.max(e1).min(e1.saturating_add(100));
        for ep in e1..=hi {
            episodes.insert(ep);
        }
    }
    match season {
        Some(s) if !episodes.is_empty() => {
            // Emby grouped notifications can summarize a contiguous span by listing only the
            // boundary episodes while declaring the total count in the title (e.g. "8 new episodes").
            if let (Some(expected), Some(&lo), Some(&hi)) =
                (expected_count, episodes.first(), episodes.last())
            {
                let span = hi.saturating_sub(lo);
                if expected > episodes.len()
                    && span <= 100
                    && (span as usize).saturating_add(1) == expected
                {
                    for ep in lo..=hi {
                        episodes.insert(ep);
                    }
                }
            }
            let label = format_episode_set(s, &episodes);
            Some(GroupedEpisodeInfo {
                season: s,
                episodes: episodes.into_iter().collect(),
                label,
            })
        }
        _ => None,
    }
}

pub(in super::super) fn episode_matches_target(
    ep: &serde_json::Value,
    target_season: Option<u32>,
    target_episodes: &[u32],
) -> bool {
    if let Some(want_season) = target_season {
        let ep_season = ep
            .get("ParentIndexNumber")
            .and_then(|v| v.as_u64())
            .and_then(|n| u32::try_from(n).ok());
        if ep_season != Some(want_season) {
            return false;
        }
    }
    if target_episodes.is_empty() {
        return true;
    }
    let Some(lo) = ep
        .get("IndexNumber")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
    else {
        return false;
    };
    let hi = ep
        .get("IndexNumberEnd")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&end| end > lo)
        .unwrap_or(lo);
    target_episodes.iter().any(|&want| want >= lo && want <= hi)
}
