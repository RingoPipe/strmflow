/// Sanitizes a GCP project display name (`4..=30` chars, only ASCII letters, digits, spaces, `'`, `-`, `!`).
pub fn sanitize_gcp_project_display_name(raw: &str, fallback_project_id: &str) -> String {
    let mut s: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, ' ' | '\'' | '-' | '!') {
                c
            } else {
                ' '
            }
        })
        .collect();
    while s.contains("  ") {
        s = s.replace("  ", " ");
    }
    s = s.trim().to_string();
    if s.len() > 30 {
        s.truncate(30);
        s = s.trim().to_string();
    }
    if s.len() < 4 {
        let mut fb: String = fallback_project_id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        if fb.len() < 4 {
            fb = "StrmFlow SA Pool".to_string();
        } else if fb.len() > 30 {
            fb.truncate(30);
        }
        return fb;
    }
    s
}

/// Returns true ONLY for user-created GCP Service Accounts (`<name>@<project>.iam.gserviceaccount.com`),
/// strictly excluding Google-managed default/system service accounts (Compute, AppEngine, etc.).
pub fn is_user_managed_sa_email(email: &str) -> bool {
    let low = email.trim().to_lowercase();
    let Some((local, domain)) = low.split_once('@') else {
        return false;
    };
    if local.is_empty() {
        return false;
    }
    let Some(proj) = domain.strip_suffix(".iam.gserviceaccount.com") else {
        return false;
    };
    if proj.is_empty() || proj.contains('.') {
        return false;
    }
    // Reject Google-managed service agent domains/prefixes
    if local.starts_with("service-") || proj.starts_with("gcp-sa-") {
        return false;
    }
    true
}

/// Extracts `<project_id>` from `<name>@<project_id>.iam.gserviceaccount.com`.
pub fn extract_gcp_project_from_sa_email(email: &str) -> Option<String> {
    if !is_user_managed_sa_email(email) {
        return None;
    }
    let low = email.trim().to_lowercase();
    let (_, domain) = low.split_once('@')?;
    let proj = domain.strip_suffix(".iam.gserviceaccount.com")?;
    if proj.is_empty() {
        None
    } else {
        Some(proj.to_string())
    }
}

/// Returns true if `group_email` is a consumer free `@googlegroups.com` address (no official REST API for members).
pub fn is_free_google_group_email(email: &str) -> bool {
    email.trim().to_lowercase().ends_with("@googlegroups.com")
}

/// Builds direct `https://groups.google.com/g/<group-prefix>/members` URL for a `@googlegroups.com` group.
pub fn free_google_group_manage_url(email: &str) -> String {
    let low = email.trim().to_lowercase();
    if let Some(prefix) = low.strip_suffix("@googlegroups.com") {
        if !prefix.is_empty() {
            return format!("https://groups.google.com/g/{}/members", prefix);
        }
    }
    "https://groups.google.com/my-groups".to_string()
}
