use regex::Regex;
use std::sync::OnceLock;

fn episode_sxe_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(.*?)[.\s_-]*S(\d{1,2})E(\d{1,4})(.*)$")
            .expect("valid static SxxExx episode regex")
    })
}

fn episode_chinese_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(.*?)[.\s_-]*第\s*(\d{1,4})\s*[集话話回](.*)$")
            .expect("valid static Chinese episode regex")
    })
}

fn episode_generic_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)^(.*?)(?:[.\s_-]+EP?(\d{1,4})|\s*\[\s*(\d{1,4})\s*\]|\s+-\s+(\d{1,4}))(.*)$",
        )
        .expect("valid static generic episode regex")
    })
}

fn is_tech_unit_suffix(tail: &str) -> bool {
    let lower = tail.to_ascii_lowercase();
    for unit in [
        "bit", "fps", "khz", "kbps", "hz", "mb", "gb", "ch", "p", "i", "k",
    ] {
        if let Some(rest) = lower.strip_prefix(unit) {
            if rest
                .chars()
                .next()
                .is_none_or(|ch| !ch.is_ascii_alphabetic())
            {
                return true;
            }
        }
    }
    false
}

pub(crate) fn parse_episode_parts(stem: &str) -> (String, Option<u32>, Option<i32>, String) {
    // Standard S01E05 or S1E05
    if let Some(c) = episode_sxe_regex().captures(stem) {
        let title = c[1].trim_matches(['.', ' ', '-', '_']).to_string();
        let s = c[2].parse::<u32>().ok();
        let e = c[3].parse::<i32>().ok();
        let tail = c[4].trim().to_string();
        return (title, s, e, tail);
    }
    // Chinese 第01集 / 第01话 / 第01話
    if let Some(c) = episode_chinese_regex().captures(stem) {
        let title = c[1].trim_matches(['.', ' ', '-', '_']).to_string();
        let e = c[2].parse::<i32>().ok();
        let tail = c[3].trim().to_string();
        return (title, None, e, tail);
    }
    // E05 / EP05 / [05] / - 05
    if let Some(c) = episode_generic_regex().captures(stem) {
        let raw_tail = c.get(5).map(|m| m.as_str()).unwrap_or("");
        let ep_m = c.get(2).or_else(|| c.get(3)).or_else(|| c.get(4));
        let parsed_num = ep_m.and_then(|m| m.as_str().parse::<i32>().ok());
        let is_year = c.get(2).is_none()
            && ep_m.is_some_and(|m| m.as_str().len() == 4)
            && parsed_num.is_some_and(|y| (1900..=2099).contains(&y));
        let is_tech_token = c.get(2).is_none() && is_tech_unit_suffix(raw_tail);
        if !is_year && !is_tech_token {
            let title = c[1].trim_matches(['.', ' ', '-', '_']).to_string();
            let tail = raw_tail.trim().to_string();
            return (title, None, parsed_num, tail);
        }
    }
    (stem.to_string(), None, None, String::new())
}
