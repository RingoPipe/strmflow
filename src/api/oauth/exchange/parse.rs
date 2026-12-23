use crate::api::{bad_request_err, err_resp};
use axum::{http::StatusCode, Json};

fn has_http_scheme(input: &str) -> bool {
    input
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
        || input
            .get(..8)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
}

fn extract_oauth_code_and_state<'a, I>(
    pairs: I,
) -> Result<(String, Option<String>), (StatusCode, Json<serde_json::Value>)>
where
    I: IntoIterator<Item = (std::borrow::Cow<'a, str>, std::borrow::Cow<'a, str>)>,
{
    let mut code: Option<String> = None;
    let mut state: Option<String> = None;
    for (k, v) in pairs {
        if k == "code" && code.is_none() {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                code = Some(trimmed.to_string());
            }
        } else if k == "state" && state.is_none() {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                state = Some(trimmed.to_string());
            }
        }
    }
    let code =
        code.ok_or_else(|| err_resp(StatusCode::BAD_REQUEST, "回调 URL 中未找到 code= 参数"))?;
    Ok((code, state))
}

pub(in super::super) fn parse_manual_oauth_code_and_state(
    raw: &str,
) -> Result<(String, Option<String>), (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "请提供授权码或回调 URL"));
    }

    if has_http_scheme(trimmed) {
        let u = url::Url::parse(trimmed).map_err(bad_request_err)?;
        return extract_oauth_code_and_state(u.query_pairs());
    }

    let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
    if let Some((_, query)) = without_fragment.split_once('?') {
        return extract_oauth_code_and_state(url::form_urlencoded::parse(query.as_bytes()));
    }

    if without_fragment
        .split('&')
        .any(|segment| segment.starts_with("code="))
    {
        return extract_oauth_code_and_state(url::form_urlencoded::parse(
            without_fragment.as_bytes(),
        ));
    }

    Ok((trimmed.to_string(), None))
}
