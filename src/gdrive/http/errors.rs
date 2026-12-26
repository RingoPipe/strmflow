pub(in crate::gdrive) fn extract_google_api_error_summary(err_text: &str) -> Option<String> {
    let trimmed = err_text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
        let err_obj = val.get("error").unwrap_or(&val);
        let reason = err_obj
            .get("errors")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.first())
            .and_then(|first| first.get("reason"))
            .and_then(|v| v.as_str())
            .or_else(|| err_obj.get("status").and_then(|v| v.as_str()))
            .or_else(|| val.get("error").and_then(|v| v.as_str()))
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let message = err_obj
            .get("message")
            .and_then(|v| v.as_str())
            .or_else(|| val.get("error_description").and_then(|v| v.as_str()))
            .map(str::trim)
            .filter(|s| !s.is_empty());
        return match (reason, message) {
            (Some(r), Some(m)) if !m.contains(r) => {
                let short_m: String = m.chars().take(120).collect();
                let short_r: String = r.chars().take(64).collect();
                Some(format!("{} ({})", short_m, short_r))
            }
            (Some(_), Some(m)) => Some(m.chars().take(140).collect()),
            (Some(r), None) => Some(r.chars().take(64).collect()),
            (None, Some(m)) => Some(m.chars().take(140).collect()),
            (None, None) => None,
        };
    }
    if trimmed.starts_with('{') || trimmed.starts_with('[') || trimmed.starts_with('<') {
        return None;
    }
    let compact: String = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.is_empty() {
        None
    } else {
        Some(compact.chars().take(140).collect())
    }
}

pub fn format_google_api_hard_error(url: &str, status: u16, err_text: &str) -> String {
    let low = err_text.to_ascii_lowercase();
    let is_gcp = url.contains("cloudresourcemanager.googleapis.com")
        || url.contains("iam.googleapis.com")
        || url.contains("serviceusage.googleapis.com");
    let is_org_group = url.contains("admin.googleapis.com")
        || url.contains("cloudidentity.googleapis.com")
        || url.contains("googleapis.com/groups/");

    if low.contains("access_token_scope_insufficient")
        || low.contains("insufficient authentication scopes")
    {
        if is_gcp {
            return "所选 OAuth 账号缺少 GCP 自动建号权限 (cloud-platform)。请点击右上角「+ 授权 GCP 建号账号」，完成带 cloud-platform 范围的 OAuth 授权后再试。".to_string();
        }
        if is_org_group {
            return "所选 OAuth 账号缺少域名组织群组管理权限。请点击右上角「+ 授权域名群组管理员」重新授权后再试。".to_string();
        }
        if url.contains("/permissions") {
            return "所选共享盘管理员账号缺少 Google Drive 完整读写权限 (drive)，请点击「+ 授权共享盘管理员」重新授权。".to_string();
        }
    }

    if low.contains("service_disabled") || low.contains("accessnotconfigured") {
        let activation_url = err_text
            .split_whitespace()
            .map(|w| w.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | '.' | ')' | '(')))
            .find(|w| {
                w.len() <= 256
                    && !w.chars().any(char::is_control)
                    && (w.starts_with("https://console.developers.google.com/")
                        || w.starts_with("https://console.cloud.google.com/"))
            });
        if let Some(link) = activation_url {
            return format!(
                "OAuth 客户端所属 GCP 项目尚未启用该 Google Cloud API，请先打开控制台启用后等待 1 分钟重试：{}",
                link
            );
        }
        return "OAuth 客户端所属 GCP 项目尚未启用所需的 Google Cloud API（Cloud Resource Manager / IAM / Service Usage），请先在 Google Cloud 控制台启用后重试。".to_string();
    }

    if low.contains("cannotshareteamdrivewithnongoogleaccounts")
        || low.contains("cannot share a shared drive with non google accounts")
    {
        return "Google 云端找不到该账号/SA（可能已在 Google Cloud 中被永久删除），无法加入共享盘；建议在账号列表执行「检测无效账号」并清理。".to_string();
    }

    let api_label = if is_gcp {
        "Google Cloud API"
    } else if is_org_group {
        "Google Admin/Group API"
    } else {
        "Google Drive API"
    };
    match extract_google_api_error_summary(err_text) {
        Some(summary) => format!("{} 返回错误 (HTTP {})：{}", api_label, status, summary),
        None => format!("{} 返回错误 (HTTP {})", api_label, status),
    }
}
