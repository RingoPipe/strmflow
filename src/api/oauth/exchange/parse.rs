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

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn has_http_scheme_handles_short_and_mixed_case_inputs() {
        assert!(!has_http_scheme(""));
        assert!(!has_http_scheme("http:"));
        assert!(!has_http_scheme("ftp://example.com"));
        assert!(has_http_scheme("HTTP://example.com"));
        assert!(has_http_scheme("HtTpS://example.com"));
    }

    #[test]
    fn parse_manual_oauth_code_and_state_handles_duplicates_fragments_and_errors() {
        assert_eq!(
            parse_manual_oauth_code_and_state("   ").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            parse_manual_oauth_code_and_state("http://[::1")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            parse_manual_oauth_code_and_state("https://example.com/cb?state=only")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );

        // First non-empty code and state win when duplicate parameters appear.
        let (code, state) = parse_manual_oauth_code_and_state(
            "HTTPS://example.com/cb?code=&code=first-code&code=second-code&state=%20&state=s1&state=s2",
        )
        .unwrap();
        assert_eq!(code, "first-code");
        assert_eq!(state.as_deref(), Some("s1"));

        // Bare query pairs with fragment strip the fragment before parsing.
        let (bare_code, bare_state) =
            parse_manual_oauth_code_and_state("state=st-bare&code=bare-123#section").unwrap();
        assert_eq!(bare_code, "bare-123");
        assert_eq!(bare_state.as_deref(), Some("st-bare"));

        // Leading question-mark query string parses code and state.
        let (q_code, q_state) =
            parse_manual_oauth_code_and_state("?code=q-code&state=q-state").unwrap();
        assert_eq!(q_code, "q-code");
        assert_eq!(q_state.as_deref(), Some("q-state"));

        // Callback URL carrying only error without code returns 400.
        assert_eq!(
            parse_manual_oauth_code_and_state("https://example.com/cb?error=access_denied")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );

        // Plain authorization code passes through with no state.
        let (raw_code, raw_state) =
            parse_manual_oauth_code_and_state("  4/0Araw-token-xyz  ").unwrap();
        assert_eq!(raw_code, "4/0Araw-token-xyz");
        assert_eq!(raw_state, None);
    }
}
