use crate::path_utils::to_windows_io_path;
use regex::Regex;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

const MAX_NFO_READ_BYTES: usize = 256 * 1024;
const MAX_NFO_GENRES: usize = 64;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedNfoMetadata {
    pub tmdb_id: Option<i64>,
    pub title: String,
    pub original_title: String,
    pub year: Option<u32>,
    pub status: String,
    pub plot: String,
    pub season_number: Option<u32>,
    pub genres: Vec<String>,
}

fn re_uniqueid_tmdb() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?is)<uniqueid\b[^>]*\btype\s*=\s*["']tmdb["'][^>]*>\s*(\d+)\s*</uniqueid>"#)
            .expect("valid uniqueid tmdb regex")
    })
}

fn re_tmdbid_tag() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?is)<tmdbid\b[^>]*>\s*(\d+)\s*</tmdbid>").expect("valid tmdbid tag regex")
    })
}

fn re_title_tag() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?is)<title\b[^>]*>(.*?)</title>").expect("valid title tag regex")
    })
}

fn re_original_title_tag() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?is)<originaltitle\b[^>]*>(.*?)</originaltitle>")
            .expect("valid originaltitle tag regex")
    })
}

fn re_year_tag() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?is)<year\b[^>]*>(.*?)</year>").expect("valid year tag regex"))
}

fn re_premiered_tag() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?is)<premiered\b[^>]*>(.*?)</premiered>").expect("valid premiered tag regex")
    })
}

fn re_status_tag() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?is)<status\b[^>]*>(.*?)</status>").expect("valid status tag regex")
    })
}

fn re_plot_tag() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?is)<plot\b[^>]*>(.*?)</plot>").expect("valid plot tag regex"))
}

fn re_season_number_tag() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?is)<seasonnumber\b[^>]*>(.*?)</seasonnumber>")
            .expect("valid seasonnumber tag regex")
    })
}

fn re_genre_tag() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?is)<genre\b[^>]*>(.*?)</genre>").expect("valid genre tag regex")
    })
}

fn extract_tag_value(xml: &str, re: &Regex) -> String {
    let Some(cap) = re.captures(xml) else {
        return String::new();
    };
    unescape_xml_entities(cap[1].trim())
}

fn unescape_xml_entities(raw: &str) -> String {
    let trimmed = raw
        .strip_prefix("<![CDATA[")
        .and_then(|s| s.strip_suffix("]]>"))
        .unwrap_or(raw)
        .trim();
    // Decode `&amp;` last so double-escaped entities like `&amp;lt;` become `&lt;` rather than `<`.
    trimmed
        .replace("&lt;", "<")
        .replace("&#60;", "<")
        .replace("&gt;", ">")
        .replace("&#62;", ">")
        .replace("&quot;", "\"")
        .replace("&#34;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&#X27;", "'")
        .replace("&#38;", "&")
        .replace("&amp;", "&")
}

#[must_use]
pub fn parse_nfo_str(xml: &str) -> ParsedNfoMetadata {
    let xml = if xml.len() > MAX_NFO_READ_BYTES {
        &xml[..xml.floor_char_boundary(MAX_NFO_READ_BYTES)]
    } else {
        xml
    };
    let tmdb_id = re_uniqueid_tmdb()
        .captures(xml)
        .or_else(|| re_tmdbid_tag().captures(xml))
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<i64>().ok())
        .filter(|&id| id > 0);

    let title = extract_tag_value(xml, re_title_tag());
    let original_title = extract_tag_value(xml, re_original_title_tag());
    let year = extract_tag_value(xml, re_year_tag())
        .chars()
        .take(4)
        .collect::<String>()
        .parse::<u32>()
        .ok()
        .filter(|y| (1900..=2100).contains(y))
        .or_else(|| {
            extract_tag_value(xml, re_premiered_tag())
                .chars()
                .take(4)
                .collect::<String>()
                .parse::<u32>()
                .ok()
                .filter(|y| (1900..=2100).contains(y))
        });
    let status = extract_tag_value(xml, re_status_tag());
    let plot = extract_tag_value(xml, re_plot_tag());
    let season_number = extract_tag_value(xml, re_season_number_tag())
        .parse::<u32>()
        .ok();
    let mut genres = Vec::new();
    for cap in re_genre_tag().captures_iter(xml) {
        if genres.len() >= MAX_NFO_GENRES {
            break;
        }
        let g = unescape_xml_entities(cap[1].trim());
        if !g.is_empty()
            && !genres
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(&g))
        {
            genres.push(g);
        }
    }

    ParsedNfoMetadata {
        tmdb_id,
        title,
        original_title,
        year,
        status,
        plot,
        season_number,
        genres,
    }
}

#[must_use]
pub fn parse_nfo_file(path: &Path) -> Option<ParsedNfoMetadata> {
    let io_path = to_windows_io_path(path);
    let file = std::fs::File::open(io_path.as_ref()).ok()?;
    if !file.metadata().ok().is_some_and(|m| m.is_file()) {
        return None;
    }
    let mut buf = Vec::new();
    file.take(MAX_NFO_READ_BYTES as u64)
        .read_to_end(&mut buf)
        .ok()?;
    let text = String::from_utf8_lossy(&buf);
    Some(parse_nfo_str(&text))
}
