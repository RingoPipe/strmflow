use crate::strm::file_ext_lower;

pub(in crate::filemanager) const VIDEO_EXTS: &[&str] = &[
    ".mkv", ".mp4", ".avi", ".ts", ".m2ts", ".iso", ".mov", ".wmv", ".flv", ".rmvb", ".webm",
];
const SUB_EXTS: &[&str] = &[".ass", ".srt", ".ssa", ".sup", ".sub", ".vtt"];
const IMG_EXTS: &[&str] = &[".jpg", ".jpeg", ".png", ".webp", ".tbn", ".svg", ".gif"];
const TEXT_EXTS: &[&str] = &[
    ".strm", ".nfo", ".xml", ".json", ".txt", ".ass", ".srt", ".ssa", ".vtt", ".log", ".ini",
    ".conf", ".yaml", ".yml", ".md",
];

pub fn classify_media_kind(name: &str, is_dir: bool) -> (String, String) {
    if is_dir {
        return (String::new(), "dir".to_string());
    }
    let ext = file_ext_lower(name);
    let kind = if ext == ".strm" {
        "strm"
    } else if VIDEO_EXTS.contains(&ext.as_str()) {
        "video"
    } else if SUB_EXTS.contains(&ext.as_str()) {
        "subtitle"
    } else if IMG_EXTS.contains(&ext.as_str()) {
        "image"
    } else if TEXT_EXTS.contains(&ext.as_str()) {
        "text"
    } else {
        "other"
    };
    (ext, kind.to_string())
}

fn is_subtitle_lang_tag(seg: &str) -> bool {
    matches!(
        seg.to_ascii_lowercase().as_str(),
        "zh" | "zh-hans"
            | "zh-hant"
            | "zh-cn"
            | "zh-tw"
            | "zh-hk"
            | "zh-sg"
            | "chs"
            | "cht"
            | "sc"
            | "tc"
            | "gb"
            | "big5"
            | "jpsc"
            | "jptc"
            | "chs&cht"
            | "cht&chs"
            | "en"
            | "eng"
            | "en-us"
            | "en-gb"
            | "ja"
            | "jp"
            | "jpn"
            | "ko"
            | "kor"
            | "fr"
            | "fra"
            | "de"
            | "deu"
            | "es"
            | "spa"
            | "ru"
            | "rus"
            | "pt"
            | "pt-br"
            | "it"
            | "ita"
            | "ar"
            | "ara"
            | "vi"
            | "vie"
            | "th"
            | "tha"
            | "default"
            | "forced"
            | "sdh"
            | "hi"
            | "cc"
    )
}

pub(super) fn split_stem_ext(name: &str, is_dir: bool) -> (String, String) {
    if is_dir {
        return (name.to_string(), String::new());
    }
    if let Some(dot) = name.rfind('.') {
        if dot > 0 && dot + 1 < name.len() {
            let mut ext_start = dot;
            let primary_ext = name[dot..].to_ascii_lowercase();
            if SUB_EXTS.contains(&primary_ext.as_str()) {
                while let Some(prev_dot) = name[..ext_start].rfind('.') {
                    if prev_dot == 0 {
                        break;
                    }
                    let tag = &name[prev_dot + 1..ext_start];
                    if is_subtitle_lang_tag(tag) {
                        ext_start = prev_dot;
                    } else {
                        break;
                    }
                }
            }
            return (name[..ext_start].to_string(), name[ext_start..].to_string());
        }
    }
    (name.to_string(), String::new())
}
