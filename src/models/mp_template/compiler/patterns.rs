pub(super) fn pattern_for_var(canon: &str, last_char: Option<char>) -> &'static str {
    let preceded_by_dot = matches!(last_char, Some('.'));
    let preceded_by_dot_or_hyphen = matches!(last_char, Some('.') | Some('-'));
    match canon {
        "title" => r".+?",
        "year" => r"(?:19|20)\d{2}",
        "season_episode" => r"[Ss]\d{1,2}[Ee]\d{1,4}(?:[-~][Ee]?\d{1,4})?",
        "season" => r"(?:[Ss])?\d{1,2}",
        "episode" => r"(?:[Ee][Pp]?)?\d{1,4}",
        "episode_title" => r"[^/\\]+?",
        "video_format" => {
            r"(?i:4320p|3840x2160|2160p|4k|uhd|1440p|1920x1080|1080p|1080i|1280x720|720p|576p|480p)"
        }
        "resource_type" => {
            r"(?i:(?:uhd[\s._-]*)?blu[\s._-]*ray(?:[\s._-]*remux)?|bd[\s._-]*remux|remux|bd[\s._-]*rip|bdmv|web[\s._-]*dl|webrip|hdtv|tvrip|dvdrip|hq|rip)"
        }
        "video_codec" => {
            r"(?i:av1|hevc(?:10)?|h\.?265|x265|avc|h\.?264|x264|vp9|vc-?1|ma10p|hi10p|10bit|8bit|12bit)(?:[\s._-]*(?i:10bit|8bit|12bit|hdr10\+?|hdr|dv|dovi))?"
        }
        "audio_codec" => {
            r"(?i:truehd(?:[\s._-]*(?:7\.1|5\.1|2\.0))?(?:[\s._-]*atmos)?|dts[\s._-]*hd[\s._-]*ma|dts[\s._-]*x|dd(?:p|\+)(?:[\s._-]*(?:7\.1|5\.1|2\.0))?(?:[\s._-]*atmos)?|e-?ac-?3|ac-?3|dd5\.1|[234]?flac(?:x[234])?|[234]?aac(?:x[234]|[\s._-]*2\.0)?|opus|dts|lpcm|pcm)"
        }
        "effect" => {
            r"(?i:dolby[\s._-]*vision|dovi|dv|hdr10\+?|hlg|hdr|ma10p|hi10p|10bit|12bit|8bit|sdr)(?:[\s._-]*(?i:hdr10\+?|hdr|dv|dovi|10bit|12bit))?"
        }
        "language" => concat!(
            r"(?:",
            r"(?:内封|内嵌|外挂)(?:简繁日|简繁英|简繁|简日|繁日|简英|繁英|中英|中日|国粤|国日|国语|粤语|简中|繁中|简体|繁体|双语|中字)(?:双语|双字|多语|特效|官字|软字幕|硬字幕|字幕){0,2}",
            r"|",
            r"(?:简繁日|简繁英|简繁|简日|繁日|简英|繁英|中英|中日|国粤|国日|国语|粤语|简中|繁中|简体|繁体|双语|中字)(?:双语|双字|多语|特效|官字|内封|内嵌|外挂|软字幕|硬字幕|字幕){0,3}",
            r")|(?i:chs&cht|chs_cht|jpsc|jptc|chs|cht|sc|tc|jpn)"
        ),
        "release_group" => {
            if preceded_by_dot_or_hyphen {
                r"[^./\\\[\]()\s]{2,48}"
            } else {
                r"[^/\\\[\]()]{2,48}"
            }
        }
        "customization" => {
            if preceded_by_dot {
                r"[^./\\]{1,48}"
            } else {
                r"[^/\\]{1,48}"
            }
        }
        _ => r"[^/\\]+?",
    }
}

pub(super) fn is_pure_separator_literal(lit: &str) -> bool {
    !lit.is_empty()
        && lit
            .chars()
            .all(|c| c.is_whitespace() || matches!(c, '.' | '-' | '_'))
}

pub(super) fn is_auto_optional_slot(canon: &str) -> bool {
    matches!(
        canon,
        "video_format"
            | "resource_type"
            | "video_codec"
            | "audio_codec"
            | "effect"
            | "language"
            | "customization"
            | "release_group"
            | "episode_title"
    )
}
