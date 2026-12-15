use super::IntegrationDispatcher;
use crate::models::{parse_specs_from_text, MoviePilotConfig, ParsedMediaSpecs};
use anyhow::{anyhow, bail, Result};
use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

#[derive(Debug, Clone, Serialize)]
pub struct MoviePilotTestResult {
    pub connected: bool,
    pub movie_rename_format: String,
    pub tv_rename_format: String,
    pub message: String,
}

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

fn normalized_base_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        bail!("请先填写 MoviePilot / NEO 服务地址");
    }
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        bail!("MoviePilot 服务地址必须以 http:// 或 https:// 开头");
    }
    Ok(trimmed.to_string())
}

fn extract_env_string(root: &Value, key: &str) -> String {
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

pub(super) async fn fetch_rename_formats(
    dispatcher: &IntegrationDispatcher,
    cfg: &MoviePilotConfig,
) -> Result<MoviePilotTestResult> {
    let base = normalized_base_url(&cfg.host)?;
    let url = format!("{}/api/v1/system/env", base);
    dispatcher.validate_outbound_url(&url)?;

    let timeout = Duration::from_secs(cfg.timeout_seconds.clamp(3, 15));
    let mut req = dispatcher
        .lan_client
        .get(&url)
        .header("Accept", "application/json")
        .timeout(timeout);
    if !cfg.api_key.trim().is_empty() {
        req = req.header("X-API-KEY", cfg.api_key.trim());
    }

    let resp = req
        .send()
        .await
        .map_err(|e| anyhow!("连接 MoviePilot 失败：{}", e.without_url()))?;
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        bail!(
            "MoviePilot 鉴权失败 (HTTP {})，请检查 API Key (API_TOKEN)",
            status.as_u16()
        );
    }
    if !status.is_success() {
        bail!(
            "MoviePilot 返回异常状态 HTTP {}：{}",
            status.as_u16(),
            body.chars().take(160).collect::<String>()
        );
    }

    let json: Value =
        serde_json::from_str(&body).map_err(|e| anyhow!("解析 MoviePilot 响应失败：{}", e))?;
    if json.get("success").and_then(|v| v.as_bool()) == Some(false) {
        let msg = json
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("接口返回失败");
        bail!("MoviePilot 接口拒绝：{}", msg);
    }

    let movie_fmt = extract_env_string(&json, "MOVIE_RENAME_FORMAT");
    let tv_fmt = extract_env_string(&json, "TV_RENAME_FORMAT");
    let mut count = 0;
    if !movie_fmt.is_empty() {
        count += 1;
    }
    if !tv_fmt.is_empty() {
        count += 1;
    }
    let message = if count > 0 {
        format!("连接成功，已读取 {} 套重命名模板", count)
    } else {
        "连接成功（未在 /api/v1/system/env 中检测到自定义重命名模板）".to_string()
    };

    Ok(MoviePilotTestResult {
        connected: true,
        movie_rename_format: movie_fmt,
        tv_rename_format: tv_fmt,
        message,
    })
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
        out.backdrop_url = json_str_field(mi, &["backdrop_path", "backdrop_image"]);
        out.poster_url = json_str_field(mi, &["poster_path", "poster_image"]);
        let year_str = json_str_field(mi, &["year"]);
        if let Ok(y) = year_str.parse::<u32>() {
            if (1900..=2100).contains(&y) {
                out.year = Some(y);
            }
        }
    }

    Some(out)
}

pub(crate) async fn recognize_media_fallback(
    dispatcher: &IntegrationDispatcher,
    cfg: &MoviePilotConfig,
    title_or_filename: &str,
) -> Option<MoviePilotRecognizeFallback> {
    if !cfg.enabled || !cfg.enable_recognize_fallback {
        return None;
    }
    let query_title = title_or_filename.trim();
    if query_title.is_empty() {
        return None;
    }
    let base = normalized_base_url(&cfg.host).ok()?;
    let encoded = url::form_urlencoded::byte_serialize(query_title.as_bytes()).collect::<String>();
    let url = format!("{}/api/v1/media/recognize?title={}", base, encoded);
    if dispatcher.validate_outbound_url(&url).is_err() {
        return None;
    }

    let timeout = Duration::from_secs(cfg.timeout_seconds.clamp(1, 10));
    let mut req = dispatcher
        .lan_client
        .get(&url)
        .header("Accept", "application/json")
        .timeout(timeout);
    if !cfg.api_key.trim().is_empty() {
        req = req.header("X-API-KEY", cfg.api_key.trim());
    }

    let resp = match req.send().await {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            tracing::debug!(
                status = r.status().as_u16(),
                "MoviePilot recognize fallback returned non-success status"
            );
            return None;
        }
        Err(e) => {
            tracing::debug!(
                error = %e.without_url(),
                "MoviePilot recognize fallback request failed, degrading gracefully"
            );
            return None;
        }
    };

    let json = resp.json::<Value>().await.ok()?;
    parse_recognize_payload(&json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_extract_env_string_supports_nested_and_flat_payloads() {
        let nested = json!({
            "success": true,
            "data": {
                "MOVIE_RENAME_FORMAT": "{{title}} ({{year}})/{{title}} {{videoFormat}}{{fileExt}}",
                "TV_RENAME_FORMAT": "{{title}}/Season {{season}}/{{title}} {{season_episode}}{{fileExt}}"
            }
        });
        assert_eq!(
            extract_env_string(&nested, "MOVIE_RENAME_FORMAT"),
            "{{title}} ({{year}})/{{title}} {{videoFormat}}{{fileExt}}"
        );
        assert_eq!(
            extract_env_string(&nested, "TV_RENAME_FORMAT"),
            "{{title}}/Season {{season}}/{{title}} {{season_episode}}{{fileExt}}"
        );

        let flat = json!({
            "MOVIE_RENAME_FORMAT": "{{title}}{{fileExt}}"
        });
        assert_eq!(
            extract_env_string(&flat, "MOVIE_RENAME_FORMAT"),
            "{{title}}{{fileExt}}"
        );
    }

    #[test]
    fn test_parse_recognize_payload_extracts_meta_and_media_fields() {
        let payload = json!({
            "meta_info": {
                "resource_pix": "1080p",
                "resource_type": "WEB-DL",
                "video_encode": "HEVC",
                "audio_encode": "FLAC",
                "resource_team": "Moozzi2"
            },
            "media_info": {
                "tmdb_id": 1814870,
                "imdb_id": "tt37741133",
                "vote_average": 7.8,
                "year": "2025",
                "overview": "OVA bonus episode",
                "backdrop_path": "https://image.tmdb.org/t/p/original/demo.jpg"
            }
        });
        let parsed = parse_recognize_payload(&payload).expect("should parse MP recognize response");
        assert_eq!(parsed.specs.resolution, "1080p");
        assert_eq!(parsed.specs.source, "WEB-DL");
        assert_eq!(parsed.specs.video_codec, "HEVC");
        assert_eq!(parsed.specs.audio_codec, "FLAC");
        assert_eq!(parsed.specs.release_group, "Moozzi2");
        assert_eq!(parsed.rating, Some(7.8));
        assert_eq!(parsed.tmdb_id, "1814870");
        assert_eq!(parsed.imdb_id, "tt37741133");
        assert_eq!(parsed.year, Some(2025));
        assert_eq!(
            parsed.backdrop_url,
            "https://image.tmdb.org/t/p/original/demo.jpg"
        );
    }
}
