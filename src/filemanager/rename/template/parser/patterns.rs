use regex::Regex;
use std::sync::OnceLock;

pub(super) fn year_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?:^|[\s.(\[_-])((?:19|20)\d{2})(?:[\s.)\]_-]|$)")
            .expect("valid static year regex")
    })
}

pub(super) fn resolution_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[\s.\[\(_-])(2160p|1080p|1080i|720p|480p|4k|uhd)(?:[\s.\]\)\_-]|$)")
            .expect("valid static resolution regex")
    })
}

pub(super) fn video_codec_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|[\s.\[\(_-])(hevc|h\.?265|x265|av1|h\.?264|x264|avc|vp9|mpeg2)(?:[\s.\]\)\_-]|$)",
        )
        .expect("valid static video codec regex")
    })
}

pub(super) fn audio_codec_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|[\s.\[\(_-])(truehd(?:\.?atmos)?|atmos|dts-?hd(?:\.?ma)?|dts|flac|e-?ac-?3|ddp(?:5\.1|2\.0)?|dd5\.1|ac3|aac|opus)(?:[\s.\]\)\_-]|$)",
        )
        .expect("valid static audio codec regex")
    })
}

pub(super) fn source_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|[\s.\[\(_-])(remux|blu-?ray|bdrip|web-?dl|webrip|hdtv|dvdrip|bdr)(?:[\s.\]\)\_-]|$)",
        )
        .expect("valid static media source regex")
    })
}

pub(super) fn subtitle_tag_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|[\s.\[\(_-])(简繁日内封|简日双语|繁日双语|简繁内封|简繁|双语|内封|chs&cht|cht&chs|jpsc|jptc|chs|cht|big5|gb)(?:[\s.\]\)\_-]|$)",
        )
        .expect("valid static subtitle tag regex")
    })
}

pub(super) fn leading_fansub_group_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\s*\[([^\[\]]{2,32})\]\s*").expect("valid static leading group regex")
    })
}

pub(super) fn trailing_release_group_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"-([A-Za-z0-9@][A-Za-z0-9._@]{1,28})$")
            .expect("valid static trailing group regex")
    })
}
