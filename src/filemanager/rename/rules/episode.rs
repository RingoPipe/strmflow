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

pub(in crate::filemanager::rename) fn parse_episode_parts(
    stem: &str,
) -> (String, Option<u32>, Option<i32>, String) {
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
        let is_bracketed_year = c
            .get(3)
            .and_then(|m| {
                let s = m.as_str();
                (s.len() == 4).then(|| s.parse::<i32>().ok()).flatten()
            })
            .is_some_and(|y| (1900..=2099).contains(&y));
        if !is_bracketed_year {
            let title = c[1].trim_matches(['.', ' ', '-', '_']).to_string();
            let ep_s = c
                .get(2)
                .or_else(|| c.get(3))
                .or_else(|| c.get(4))
                .map(|m| m.as_str());
            let e = ep_s.and_then(|v| v.parse::<i32>().ok());
            let tail = c[5].trim().to_string();
            return (title, None, e, tail);
        }
    }
    (stem.to_string(), None, None, String::new())
}
