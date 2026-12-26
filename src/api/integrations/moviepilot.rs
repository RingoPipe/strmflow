use crate::api::config::target_origin_matches;
use crate::api::{bad_request_err, ApiResult, ApiState};
use crate::integrations::MoviePilotTestResult;
use crate::models::{parse_media_specs_with_templates, MoviePilotConfig, MpTemplateParseResult};
use axum::{extract::State, http::StatusCode, Json};
use serde::Deserialize;

const MAX_MOVIEPILOT_HOST_BYTES: usize = 2048;
const MAX_MOVIEPILOT_MEDIA_KIND_BYTES: usize = 64;
const MAX_MOVIEPILOT_TEMPLATE_BYTES: usize = 2048;

fn validate_moviepilot_host(host: &str) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if host.chars().any(char::is_control) {
        return Err(bad_request_err("MoviePilot 服务地址长度超限或包含非法字符"));
    }
    let trimmed = host.trim();
    if trimmed.is_empty() {
        return Err(bad_request_err("MoviePilot 服务地址不能为空"));
    }
    if trimmed.len() > MAX_MOVIEPILOT_HOST_BYTES {
        return Err(bad_request_err("MoviePilot 服务地址长度超限或包含非法字符"));
    }
    Ok(())
}

fn hydrate_moviepilot_api_key(st: &ApiState, cfg: &mut MoviePilotConfig) {
    if cfg.clear_api_key {
        cfg.api_key.clear();
        return;
    }
    if cfg.api_key.trim().is_empty() {
        if let Ok(existing) = st.coord.db.load_config() {
            if target_origin_matches(&cfg.host, &existing.moviepilot.host) {
                cfg.api_key = existing.moviepilot.api_key;
            }
        }
    }
}

pub(super) async fn test_moviepilot_connection(
    State(st): State<ApiState>,
    Json(mut cfg): Json<MoviePilotConfig>,
) -> ApiResult<MoviePilotTestResult> {
    validate_moviepilot_host(&cfg.host)?;
    hydrate_moviepilot_api_key(&st, &mut cfg);
    let res = st
        .coord
        .dispatcher
        .test_moviepilot_connection(&cfg)
        .await
        .map_err(bad_request_err)?;
    st.coord
        .emit_log("SUCCESS", "MoviePilot", res.message.clone());
    Ok(Json(res))
}

pub(super) async fn sync_moviepilot_templates(
    State(st): State<ApiState>,
    Json(mut cfg): Json<MoviePilotConfig>,
) -> ApiResult<MoviePilotTestResult> {
    validate_moviepilot_host(&cfg.host)?;
    hydrate_moviepilot_api_key(&st, &mut cfg);
    let res = st
        .coord
        .dispatcher
        .test_moviepilot_connection(&cfg)
        .await
        .map_err(bad_request_err)?;
    st.coord.emit_log(
        "SUCCESS",
        "MoviePilot",
        format!("已同步 MoviePilot 命名模板：{}", res.message),
    );
    Ok(Json(res))
}

#[derive(Deserialize)]
pub(super) struct TestMoviePilotParseReq {
    pub sample: String,
    #[serde(default)]
    pub media_kind: String,
    #[serde(default)]
    pub movie_rename_format: String,
    #[serde(default)]
    pub tv_rename_format: String,
}

const MAX_MOVIEPILOT_PARSE_SAMPLE_BYTES: usize = 2048;

pub(super) async fn test_moviepilot_parse(
    Json(req): Json<TestMoviePilotParseReq>,
) -> ApiResult<MpTemplateParseResult> {
    let trimmed = req.sample.trim();
    if trimmed.is_empty() {
        return Err(bad_request_err("请输入待测试的文件名或路径"));
    }
    if req.sample.len() > MAX_MOVIEPILOT_PARSE_SAMPLE_BYTES
        || req.sample.chars().any(char::is_control)
    {
        return Err(bad_request_err(format!(
            "待测试样本长度不能超过 {} 字节且不能包含控制字符",
            MAX_MOVIEPILOT_PARSE_SAMPLE_BYTES
        )));
    }
    if req.media_kind.len() > MAX_MOVIEPILOT_MEDIA_KIND_BYTES
        || req.media_kind.chars().any(char::is_control)
    {
        return Err(bad_request_err("媒体类型参数无效"));
    }
    if req.movie_rename_format.len() > MAX_MOVIEPILOT_TEMPLATE_BYTES
        || req.movie_rename_format.contains('\0')
        || req.tv_rename_format.len() > MAX_MOVIEPILOT_TEMPLATE_BYTES
        || req.tv_rename_format.contains('\0')
    {
        return Err(bad_request_err("命名模板长度超限或包含非法字符"));
    }
    let res = parse_media_specs_with_templates(
        trimmed,
        &req.media_kind,
        &req.movie_rename_format,
        &req.tv_rename_format,
    );
    Ok(Json(res))
}

#[cfg(test)]
mod moviepilot_parse_tests {
    use super::*;

    #[test]
    fn moviepilot_host_validator_rejects_empty_control_and_oversized_hosts() {
        assert_eq!(
            validate_moviepilot_host("   ").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_moviepilot_host("http://127.0.0.1:3000\r\n")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_moviepilot_host(&"h".repeat(MAX_MOVIEPILOT_HOST_BYTES + 1))
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert!(validate_moviepilot_host("http://127.0.0.1:3000").is_ok());
    }

    #[tokio::test]
    async fn test_moviepilot_parse_rejects_empty_and_oversized_samples() {
        let empty_err = test_moviepilot_parse(Json(TestMoviePilotParseReq {
            sample: "   ".to_string(),
            media_kind: String::new(),
            movie_rename_format: String::new(),
            tv_rename_format: String::new(),
        }))
        .await
        .expect_err("empty sample should be rejected");
        assert_eq!(empty_err.0, StatusCode::BAD_REQUEST);

        let oversized_err = test_moviepilot_parse(Json(TestMoviePilotParseReq {
            sample: "a".repeat(MAX_MOVIEPILOT_PARSE_SAMPLE_BYTES + 1),
            media_kind: "movie".to_string(),
            movie_rename_format: "{{title}} ({{year}}){{fileExt}}".to_string(),
            tv_rename_format: String::new(),
        }))
        .await
        .expect_err("oversized sample should be rejected");
        assert_eq!(oversized_err.0, StatusCode::BAD_REQUEST);

        let oversized_tpl = test_moviepilot_parse(Json(TestMoviePilotParseReq {
            sample: "Movie.2026.1080p.mkv".to_string(),
            media_kind: "movie".to_string(),
            movie_rename_format: "x".repeat(MAX_MOVIEPILOT_TEMPLATE_BYTES + 1),
            tv_rename_format: String::new(),
        }))
        .await
        .expect_err("oversized template should be rejected");
        assert_eq!(oversized_tpl.0, StatusCode::BAD_REQUEST);

        let boundary_ok = test_moviepilot_parse(Json(TestMoviePilotParseReq {
            sample: format!(
                "{} 1080p.mkv",
                "a".repeat(MAX_MOVIEPILOT_PARSE_SAMPLE_BYTES - 10)
            ),
            media_kind: "movie".to_string(),
            movie_rename_format: String::new(),
            tv_rename_format: String::new(),
        }))
        .await
        .expect("2048-byte sample should succeed");
        assert_eq!(boundary_ok.0.specs.resolution, "1080p");
    }
}
