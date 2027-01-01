use super::super::types::{BangumiEpisodeInfo, BangumiSubjectDetail};
use std::collections::BTreeMap;

fn has_standalone_token(lower: &str, token: &str) -> bool {
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| part == token)
}

pub(super) fn is_non_tv_spin_off_title(name: &str, name_cn: &str) -> bool {
    let combined = format!("{} {}", name, name_cn).to_ascii_lowercase();
    combined.contains("ova")
        || combined.contains("oad")
        || combined.contains("剧场版")
        || combined.contains("劇場版")
        || combined.contains("movie")
        || combined.contains("电影")
        || combined.contains("映画")
        || combined.contains("外传")
        || combined.contains("外伝")
        || combined.contains("总集篇")
        || combined.contains("総集編")
        || combined.contains("特别篇")
        || combined.contains("特別編")
        || has_standalone_token(&combined, "sp")
}

/// Returns true when a Bangumi sequel entry is an OVA/Movie/Special bridge
/// rather than a numbered TV/WEB season. We still traverse through its sequels
/// so chains like `S1 -> OVA 外传 -> S2` or `S2 -> 剧场版 -> S3` stay connected.
pub fn is_bangumi_bridge_subject(detail: &BangumiSubjectDetail) -> bool {
    let plat = detail.platform.trim().to_ascii_lowercase();
    if !plat.is_empty()
        && !matches!(
            plat.as_str(),
            "tv" | "web" | "动画" | "番剧" | "tv动画" | "网络动画"
        )
    {
        return true;
    }
    is_non_tv_spin_off_title(&detail.name, &detail.name_cn)
}

fn parse_cn_small_number(s: &str) -> Option<u32> {
    if let Ok(n) = s.parse::<u32>() {
        return (1..=20).contains(&n).then_some(n);
    }
    match s {
        "一" => Some(1),
        "二" | "两" | "兩" => Some(2),
        "三" => Some(3),
        "四" => Some(4),
        "五" => Some(5),
        "六" => Some(6),
        "七" => Some(7),
        "八" => Some(8),
        "九" => Some(9),
        "十" => Some(10),
        "十一" => Some(11),
        "十二" => Some(12),
        _ => None,
    }
}

fn extract_season_from_single_title(raw: &str) -> Option<u32> {
    let chars: Vec<char> = raw.chars().collect();
    // Pattern 1: 第N季 / 第N期 (explicitly exclude 第N部分 / 第N话 / 第N集)
    for i in 0..chars.len() {
        if chars[i] != '第' {
            continue;
        }
        let mut j = i + 1;
        while j < chars.len() && chars[j].is_whitespace() {
            j += 1;
        }
        let start = j;
        while j < chars.len()
            && (chars[j].is_ascii_digit()
                || matches!(
                    chars[j],
                    '一' | '二'
                        | '两'
                        | '兩'
                        | '三'
                        | '四'
                        | '五'
                        | '六'
                        | '七'
                        | '八'
                        | '九'
                        | '十'
                ))
        {
            j += 1;
        }
        if j == start || j >= chars.len() {
            continue;
        }
        let unit = chars[j];
        if unit == '季' || unit == '期' {
            let num_str: String = chars[start..j].iter().collect();
            if let Some(n) = parse_cn_small_number(&num_str) {
                return Some(n);
            }
        }
    }

    let lower = raw.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    // Pattern 2: "season N"
    if let Some(pos) = lower.find("season") {
        let rest = lower[pos + 6..].trim_start_matches(|c: char| c.is_whitespace() || c == '.');
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = digits.parse::<u32>() {
            if (1..=20).contains(&n) {
                return Some(n);
            }
        }
    }
    // Pattern 3: "2nd season" / "3rd season" / "4th season"
    for idx in 0..bytes.len() {
        if !bytes[idx].is_ascii_digit() {
            continue;
        }
        if idx > 0 && bytes[idx - 1].is_ascii_alphanumeric() {
            continue;
        }
        let mut end = idx;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        let tail = lower[end..].trim_start();
        let after_ord = tail
            .strip_prefix("nd")
            .or_else(|| tail.strip_prefix("rd"))
            .or_else(|| tail.strip_prefix("th"))
            .map(str::trim_start);
        if after_ord.is_some_and(|s| s.starts_with("season")) {
            if let Ok(n) = lower[idx..end].parse::<u32>() {
                if (2..=20).contains(&n) {
                    return Some(n);
                }
            }
        }
    }
    None
}

pub(crate) fn extract_bangumi_season_hint(name: &str, name_cn: &str) -> Option<u32> {
    extract_season_from_single_title(name_cn).or_else(|| extract_season_from_single_title(name))
}

fn title_is_split_part(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("后半部分")
        || lower.contains("後半部分")
        || lower.contains("后篇")
        || lower.contains("後編")
        || lower.contains("後篇")
        || lower.contains("下篇")
        || lower.contains("下半")
        || lower.contains("第2部分")
        || lower.contains("第二部分")
        || lower.contains("第3部分")
        || lower.contains("第三部分")
        || lower.contains("第3·4部分")
        || lower.contains("第4部分")
        || lower.contains("第5部分")
        || lower.contains("第2クール")
        || lower.contains("第3クール")
        || lower.contains("第4クール")
        || lower.contains("2nd cour")
        || lower.contains("3rd cour")
    {
        return true;
    }
    for prefix in ["part ", "part.", "cour ", "cour."] {
        if let Some(pos) = lower.find(prefix) {
            let rest = lower[pos + prefix.len()..].trim_start();
            if rest
                .chars()
                .next()
                .is_some_and(|c| ('2'..='9').contains(&c))
            {
                return true;
            }
        }
    }
    false
}

pub(crate) fn is_bangumi_split_part(name: &str, name_cn: &str) -> bool {
    title_is_split_part(name_cn) || title_is_split_part(name)
}

fn merge_split_cour_into_season(target: &mut BangumiSubjectDetail, part: BangumiSubjectDetail) {
    let cur_max_ep = target
        .episodes
        .iter()
        .map(|e| e.ep)
        .max()
        .unwrap_or(0)
        .max(target.total_episodes);
    let part_min_ep = part.episodes.iter().map(|e| e.ep).min().unwrap_or(1);
    let offset = if part_min_ep <= cur_max_ep {
        cur_max_ep
    } else {
        0
    };

    for ep in part.episodes {
        let shifted_ep = ep.ep.saturating_add(offset);
        target.episodes.push(BangumiEpisodeInfo {
            sort: ep.sort.saturating_add(offset),
            ep: shifted_ep,
            name: ep.name,
            airdate: ep.airdate,
        });
    }
    target.episodes.sort_by_key(|e| e.ep);
    let merged_ep_len = u32::try_from(target.episodes.len()).unwrap_or(u32::MAX);
    target.total_episodes = target
        .total_episodes
        .saturating_add(part.total_episodes)
        .max(merged_ep_len);
}

/// Maps a raw ordered Bangumi sequel chain (starting at the root Season 1 subject)
/// into numbered seasons (`1 => S1, 2 => S2, ...`), skipping OVA/Movie bridges and
/// merging split-cour parts (e.g. `第三季` + `第三季 第2部分`, `无职转生` + `第2部分`)
/// while preserving split-part entries as Season 2 when they represent local `Season 2`.
pub fn map_bangumi_chain_to_seasons(
    chain: Vec<BangumiSubjectDetail>,
    local_season_max: &BTreeMap<u32, u32>,
) -> BTreeMap<u32, BangumiSubjectDetail> {
    let mut tv_chain: Vec<BangumiSubjectDetail> = Vec::with_capacity(chain.len());
    for (idx, item) in chain.into_iter().enumerate() {
        if idx == 0 {
            tv_chain.push(item);
            continue;
        }
        if is_bangumi_bridge_subject(&item) {
            continue;
        }
        // Skip unscheduled TBA placeholders (0 episodes & empty episode list).
        if item.total_episodes == 0 && item.episodes.is_empty() {
            continue;
        }
        tv_chain.push(item);
    }

    let mut out: BTreeMap<u32, BangumiSubjectDetail> = BTreeMap::new();
    let mut iter = tv_chain.into_iter().enumerate().peekable();
    let Some((_, root)) = iter.next() else {
        return out;
    };
    let mut cur_season: u32 = 1;
    out.insert(1, root);

    let remaining: Vec<BangumiSubjectDetail> = iter.map(|(_, item)| item).collect();
    for (i, item) in remaining.iter().enumerate() {
        let hint = extract_bangumi_season_hint(&item.name, &item.name_cn);
        let is_part = is_bangumi_split_part(&item.name, &item.name_cn);

        if hint == Some(cur_season) {
            if let Some(cur_entry) = out.get_mut(&cur_season) {
                merge_split_cour_into_season(cur_entry, item.clone());
            }
            continue;
        }

        if cur_season == 1 && hint.is_none() && is_part {
            let has_explicit_s2_ahead = remaining[i + 1..]
                .iter()
                .any(|ahead| extract_bangumi_season_hint(&ahead.name, &ahead.name_cn) == Some(2));
            let cur_s1_eps = out.get(&1).map(|s| s.total_episodes).unwrap_or(0);
            let local_s1_max = local_season_max.get(&1).copied().unwrap_or(0);
            if has_explicit_s2_ahead || (cur_s1_eps > 0 && local_s1_max > cur_s1_eps) {
                if let Some(cur_entry) = out.get_mut(&1) {
                    merge_split_cour_into_season(cur_entry, item.clone());
                }
                continue;
            }
        }

        cur_season = match hint {
            Some(s) if s > cur_season => s,
            _ => cur_season.saturating_add(1),
        };
        out.entry(cur_season)
            .and_modify(|existing| merge_split_cour_into_season(existing, item.clone()))
            .or_insert_with(|| item.clone());
    }

    out
}

/// Counts how many distinct numbered seasons `chain` currently covers, used to stop
/// walking Bangumi `/subjects` once `max_local_season` + 1 lookahead season is resolved.
pub(crate) fn count_mapped_seasons_reached(
    chain: &[BangumiSubjectDetail],
    local_season_max: &BTreeMap<u32, u32>,
) -> u32 {
    if chain.is_empty() {
        return 0;
    }
    let mapped = map_bangumi_chain_to_seasons(chain.to_vec(), local_season_max);
    mapped.keys().copied().max().unwrap_or(1)
}
