use crate::models::{parse_specs_from_text, ParsedMediaSpecs};
use serde_json::Value;

#[derive(Debug, Clone, Default)]
pub(crate) struct MoviePilotRecognizeFallback {
    pub specs: ParsedMediaSpecs,
    pub rating: Option<f64>,
    pub tmdb_id: String,
    pub imdb_id: String,
    pub overview: String,
    pub backdrop_url: String,
    pub poster_url: String,
    pub year: Option<u32>,
}

pub(super) fn extract_env_string(root: &Value, key: &str) -> String {
    let candidates = [
        root.get("data").and_then(|d| d.get(key)),
        root.get("env").and_then(|d| d.get(key)),
        root.get(key),
    ];
    for cand in candidates {
        if let Some(s) = cand.and_then(|v| v.as_str()) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    String::new()
}

fn json_str_field(obj: &Value, keys: &[&str]) -> String {
    for &k in keys {
        if let Some(v) = obj.get(k) {
            if let Some(s) = v.as_str() {
                let t = s.trim();
                if !t.is_empty() {
                    return t.to_string();
                }
            } else if let Some(n) = v.as_i64() {
                if n > 0 {
                    return n.to_string();
                }
            }
        }
    }
    String::new()
}

fn sanitize_media_image_ref(raw: String) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return String::new();
    }
    if trimmed.starts_with('/') {
        if trimmed.starts_with("//") {
            return String::new();
        }
        return trimmed.to_string();
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return String::new();
    };
    if matches!(parsed.scheme(), "http" | "https")
        && parsed.host_str().is_some_and(|h| !h.trim().is_empty())
        && parsed.username().is_empty()
        && parsed.password().is_none()
    {
        trimmed.to_string()
    } else {
        String::new()
    }
}

pub(crate) fn parse_recognize_payload(json: &Value) -> Option<MoviePilotRecognizeFallback> {
    let root = json.get("data").filter(|v| v.is_object()).unwrap_or(json);
    let meta = root.get("meta_info").filter(|v| v.is_object());
    let media = root.get("media_info").filter(|v| v.is_object());
    if meta.is_none() && media.is_none() {
        return None;
    }

    let mut out = MoviePilotRecognizeFallback::default();

    if let Some(m) = meta {
        let mut combined_tokens = Vec::new();
        for key in [
            "resource_pix",
            "resource_type",
            "edition",
            "video_encode",
            "audio_encode",
            "resource_effect",
        ] {
            let v = json_str_field(m, &[key]);
            if !v.is_empty() {
                combined_tokens.push(v);
            }
        }
        if !combined_tokens.is_empty() {
            out.specs
                .merge_fallback(parse_specs_from_text(&combined_tokens.join(" "), false));
        }
        let team = json_str_field(m, &["resource_team", "release_group", "releaseGroup"]);
        if !team.is_empty() {
            out.specs.release_group = team;
        }
    }

    if let Some(mi) = media {
        if let Some(score) = mi.get("vote_average").and_then(|v| v.as_f64()) {
            if score > 0.0 && score <= 10.0 {
                out.rating = Some(score);
            }
        }
        out.tmdb_id = json_str_field(mi, &["tmdb_id", "tmdbid"]);
        out.imdb_id = json_str_field(mi, &["imdb_id", "imdbid"]);
        out.overview = json_str_field(mi, &["overview"]);
        out.backdrop_url =
            sanitize_media_image_ref(json_str_field(mi, &["backdrop_path", "backdrop_image"]));
        out.poster_url =
            sanitize_media_image_ref(json_str_field(mi, &["poster_path", "poster_image"]));
        let year_str = json_str_field(mi, &["year"]);
        if let Ok(y) = year_str.parse::<u32>() {
            if (1900..=2100).contains(&y) {
                out.year = Some(y);
            }
        }
    }

    Some(out)
}
