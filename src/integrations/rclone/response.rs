use crate::outbound::truncate_body_for_log;

pub(super) fn redact_rclone_secret(raw: &str, password: &str) -> String {
    let trimmed = password.trim();
    if trimmed.is_empty() {
        raw.to_string()
    } else {
        raw.replace(trimmed, "***")
    }
}

pub(super) fn inspect_rclone_json_body(
    body: &str,
    password: &str,
) -> std::result::Result<(), String> {
    if body.trim().is_empty() {
        return Ok(());
    }
    let val: serde_json::Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(_) => {
            return Err(redact_rclone_secret(
                &format!("invalid JSON: {}", truncate_body_for_log(body, 128)),
                password,
            ));
        }
    };
    if !val.is_object() {
        return Err(redact_rclone_secret(
            &format!(
                "unexpected non-object JSON: {}",
                truncate_body_for_log(body, 128)
            ),
            password,
        ));
    }
    if let Some(err_msg) = val
        .get("error")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Err(redact_rclone_secret(
            &truncate_body_for_log(err_msg, 160),
            password,
        ));
    }
    if let Some(result_map) = val.get("result").and_then(|v| v.as_object()) {
        let mut failed = Vec::new();
        for (path, status_val) in result_map {
            let status_str = status_val.as_str().unwrap_or_default();
            if status_str != "OK" {
                let detail = if status_str.is_empty() {
                    status_val.to_string()
                } else {
                    status_str.to_string()
                };
                failed.push(format!("{}={}", path, detail));
            }
        }
        if !failed.is_empty() {
            failed.sort();
            return Err(redact_rclone_secret(
                &truncate_body_for_log(&failed.join(", "), 160),
                password,
            ));
        }
    }
    Ok(())
}
