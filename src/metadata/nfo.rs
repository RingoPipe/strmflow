use crate::path_utils::to_windows_io_path;
use regex::Regex;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

const MAX_NFO_READ_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedNfoMetadata {
    pub tmdb_id: Option<i64>,
    pub title: String,
    pub original_title: String,
    pub year: Option<u32>,
    pub status: String,
    pub plot: String,
    pub season_number: Option<u32>,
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
        Regex::new(r"(?is)<tmdbid>\s*(\d+)\s*</tmdbid>").expect("valid tmdbid tag regex")
    })
}

fn re_simple_tag(tag: &str) -> Option<Regex> {
    Regex::new(&format!(r"(?is)<{tag}>(.*?)</{tag}>")).ok()
}

fn extract_tag_value(xml: &str, tag: &str) -> String {
    let Some(re) = re_simple_tag(tag) else {
        return String::new();
    };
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
    trimmed
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
}

#[must_use]
pub fn parse_nfo_str(xml: &str) -> ParsedNfoMetadata {
    let tmdb_id = re_uniqueid_tmdb()
        .captures(xml)
        .or_else(|| re_tmdbid_tag().captures(xml))
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<i64>().ok())
        .filter(|&id| id > 0);

    let title = extract_tag_value(xml, "title");
    let original_title = extract_tag_value(xml, "originaltitle");
    let year = extract_tag_value(xml, "year")
        .chars()
        .take(4)
        .collect::<String>()
        .parse::<u32>()
        .ok()
        .filter(|y| (1900..=2100).contains(y))
        .or_else(|| {
            extract_tag_value(xml, "premiered")
                .chars()
                .take(4)
                .collect::<String>()
                .parse::<u32>()
                .ok()
                .filter(|y| (1900..=2100).contains(y))
        });
    let status = extract_tag_value(xml, "status");
    let plot = extract_tag_value(xml, "plot");
    let season_number = extract_tag_value(xml, "seasonnumber").parse::<u32>().ok();

    ParsedNfoMetadata {
        tmdb_id,
        title,
        original_title,
        year,
        status,
        plot,
        season_number,
    }
}

#[must_use]
pub fn parse_nfo_file(path: &Path) -> Option<ParsedNfoMetadata> {
    let io_path = to_windows_io_path(path);
    let file = std::fs::File::open(io_path.as_ref()).ok()?;
    let mut buf = Vec::new();
    file.take(MAX_NFO_READ_BYTES as u64)
        .read_to_end(&mut buf)
        .ok()?;
    let text = String::from_utf8_lossy(&buf);
    Some(parse_nfo_str(&text))
}
