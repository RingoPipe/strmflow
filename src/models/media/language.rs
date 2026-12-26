use regex::Regex;
use std::sync::OnceLock;

const CJK_SUBTITLE_LANG_PATTERN: &str = concat!(
    r"(?:",
    r"(?:内封|内嵌|外挂)(?:简繁日|简繁英|简繁|简日|繁日|简英|繁英|中英|中日|国粤|国日|国语|粤语|简中|繁中|简体|繁体|双语|中字)(?:双语|双字|多语|特效|官字|软字幕|硬字幕|字幕){0,2}",
    r"|",
    r"(?:简繁日|简繁英|简繁|简日|繁日|简英|繁英|中英|中日|国粤|国日|国语|粤语|简中|繁中|简体|繁体|中字)(?:双语|双字|多语|特效|官字|内封|内嵌|外挂|软字幕|硬字幕|字幕){0,3}",
    r")",
);

pub(super) fn extract_language_with_span(scan: &str) -> (String, Option<usize>) {
    static RE_CJK_LANG: OnceLock<Regex> = OnceLock::new();
    static RE_BRACKET_SEG: OnceLock<Regex> = OnceLock::new();

    if scan.trim().is_empty() {
        return (String::new(), None);
    }

    // Prefer explicit CJK subtitle/language tags like `简繁日内封`, `简繁特效`, `简日双语内封`, `内封简繁特效`, `中英双字`, `国粤双语`
    let re_cjk = RE_CJK_LANG.get_or_init(|| Regex::new(CJK_SUBTITLE_LANG_PATTERN).unwrap());
    if let Some(m) = re_cjk.find(scan) {
        return (m.as_str().to_string(), Some(m.end()));
    }

    // Fallback to ASCII subtitle/language tags strictly inside `[...]` or `【...】`
    let re_bracket = RE_BRACKET_SEG
        .get_or_init(|| Regex::new(r"(?:\[([^\[\]]{2,96})\]|【([^【】]{2,96})】)").unwrap());
    let mut has_sc = false;
    let mut has_tc = false;
    let mut has_jp = false;
    let mut max_end: Option<usize> = None;
    for caps in re_bracket.captures_iter(scan) {
        let seg = caps
            .get(1)
            .or_else(|| caps.get(2))
            .map_or("", |m| m.as_str().trim());
        let mut matched_seg = false;
        for raw_chunk in
            seg.split(|c: char| c.is_whitespace() || matches!(c, '&' | '+' | '/' | ',' | '_' | '|'))
        {
            let chunk = raw_chunk.trim();
            if chunk.is_empty() || chunk.contains('-') {
                continue;
            }
            match chunk.to_ascii_lowercase().as_str() {
                "chs" | "sc" => {
                    has_sc = true;
                    matched_seg = true;
                }
                "gb" if !seg.chars().any(|c| c.is_ascii_digit()) => {
                    has_sc = true;
                    matched_seg = true;
                }
                "cht" | "big5" | "tc" => {
                    has_tc = true;
                    matched_seg = true;
                }
                "jpn" | "jp" => {
                    has_jp = true;
                    matched_seg = true;
                }
                "jpsc" => {
                    has_jp = true;
                    has_sc = true;
                    matched_seg = true;
                }
                "jptc" => {
                    has_jp = true;
                    has_tc = true;
                    matched_seg = true;
                }
                _ => {}
            }
        }
        if matched_seg {
            if let Some(full) = caps.get(0) {
                let end = full.end();
                max_end = Some(max_end.map_or(end, |prev| prev.max(end)));
            }
        }
    }
    let lang = match (has_sc, has_tc, has_jp) {
        (true, true, true) => "简繁日".to_string(),
        (true, true, false) => "简繁".to_string(),
        (true, false, true) => "简日双语".to_string(),
        (false, true, true) => "繁日双语".to_string(),
        (true, false, false) => "简中".to_string(),
        (false, true, false) => "繁中".to_string(),
        _ => String::new(),
    };
    (lang, max_end)
}

pub(crate) fn extract_language_from_text(scan: &str) -> String {
    extract_language_with_span(scan).0
}
