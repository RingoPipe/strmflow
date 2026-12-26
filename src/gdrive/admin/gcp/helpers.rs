/// Sanitizes a GCP project display name (`4..=30` chars, only ASCII letters, digits, spaces, `'`, `-`, `!`).
pub fn sanitize_gcp_project_display_name(raw: &str, fallback_project_id: &str) -> String {
    let mut s = String::with_capacity(raw.len().min(30));
    let mut prev_space = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '\'' | '-' | '!') {
            s.push(ch);
            prev_space = false;
        } else if !prev_space && !s.is_empty() {
            s.push(' ');
            prev_space = true;
        }
    }
    while s.ends_with(' ') {
        s.pop();
    }
    if s.len() > 30 {
        s.truncate(30);
        while s.ends_with(' ') {
            s.pop();
        }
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
    extract_gcp_project_from_sa_email(email).is_some()
}

/// Extracts `<project_id>` from `<name>@<project_id>.iam.gserviceaccount.com`.
pub fn extract_gcp_project_from_sa_email(email: &str) -> Option<String> {
    let low = email.trim().to_ascii_lowercase();
    let (local, domain) = low.split_once('@')?;
    if local.is_empty()
        || !local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return None;
    }
    let proj = domain.strip_suffix(".iam.gserviceaccount.com")?;
    if proj.is_empty()
        || proj.contains('.')
        || !proj.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return None;
    }
    // Reject Google-managed service agent domains/prefixes
    if local.starts_with("service-") || proj.starts_with("gcp-sa-") {
        return None;
    }
    Some(proj.to_string())
}

/// Returns true if `group_email` is a consumer free `@googlegroups.com` address (no official REST API for members).
pub fn is_free_google_group_email(email: &str) -> bool {
    let Some((local, domain)) = email.trim().split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !local.bytes().any(|b| {
            b.is_ascii_control()
                || b.is_ascii_whitespace()
                || matches!(b, b'/' | b'\\' | b'?' | b'#' | b'@')
        })
        && domain.eq_ignore_ascii_case("googlegroups.com")
}

/// Builds direct `https://groups.google.com/g/<group-prefix>/members` URL for a `@googlegroups.com` group.
pub fn free_google_group_manage_url(email: &str) -> String {
    let low = email.trim().to_ascii_lowercase();
    if let Some(prefix) = low.strip_suffix("@googlegroups.com") {
        let is_safe = !prefix.is_empty()
            && prefix != "."
            && prefix != ".."
            && !prefix.contains("..")
            && !prefix.bytes().any(|b| {
                b.is_ascii_control()
                    || b.is_ascii_whitespace()
                    || matches!(b, b'/' | b'\\' | b'?' | b'#' | b'@')
            });
        if is_safe {
            let encoded = super::super::encode_admin_path_segment(prefix);
            return format!("https://groups.google.com/g/{}/members", encoded);
        }
    }
    "https://groups.google.com/my-groups".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_gcp_project_display_name_boundaries_and_fallback() {
        assert_eq!(
            sanitize_gcp_project_display_name("  My@@Project!!  ", "fallback-1"),
            "My Project!!"
        );
        assert_eq!(
            sanitize_gcp_project_display_name("ab", "proj-12345"),
            "proj-12345"
        );
        assert_eq!(
            sanitize_gcp_project_display_name("中文", "x"),
            "StrmFlow SA Pool"
        );
        let truncated = sanitize_gcp_project_display_name(
            "Very Long Project Display Name Beyond Thirty Chars",
            "fb-id",
        );
        assert!(truncated.len() <= 30);
        assert!(!truncated.ends_with(' '));
    }

    #[test]
    fn test_user_managed_sa_email_and_project_extraction() {
        assert!(is_user_managed_sa_email(
            "  Bot-01@My-Proj-123.iam.gserviceaccount.com  "
        ));
        assert_eq!(
            extract_gcp_project_from_sa_email("Bot-01@My-Proj-123.iam.gserviceaccount.com"),
            Some("my-proj-123".to_string())
        );

        assert!(!is_user_managed_sa_email(""));
        assert!(!is_user_managed_sa_email("@proj.iam.gserviceaccount.com"));
        assert!(!is_user_managed_sa_email("bot@.iam.gserviceaccount.com"));
        assert!(!is_user_managed_sa_email(
            "bot@sub.proj.iam.gserviceaccount.com"
        ));
        assert!(!is_user_managed_sa_email(
            "service-123@gcp-sa-drive.iam.gserviceaccount.com"
        ));
        assert!(!is_user_managed_sa_email(
            "12345-compute@developer.gserviceaccount.com"
        ));
        assert_eq!(
            extract_gcp_project_from_sa_email("service-123@proj.iam.gserviceaccount.com"),
            None
        );
    }

    #[test]
    fn test_free_google_group_email_and_manage_url() {
        assert!(is_free_google_group_email("My-Pool@GoogleGroups.com"));
        assert!(!is_free_google_group_email("@googlegroups.com"));
        assert!(!is_free_google_group_email("team@company.org"));

        assert_eq!(
            free_google_group_manage_url("  My-Pool@GoogleGroups.com "),
            "https://groups.google.com/g/my-pool/members"
        );
        assert_eq!(
            free_google_group_manage_url("@googlegroups.com"),
            "https://groups.google.com/my-groups"
        );
        assert_eq!(
            free_google_group_manage_url("team@company.org"),
            "https://groups.google.com/my-groups"
        );
        assert!(!is_user_managed_sa_email(
            "bot/../../x@proj.iam.gserviceaccount.com"
        ));
        assert!(!is_user_managed_sa_email(
            "bot@proj?x=1.iam.gserviceaccount.com"
        ));
        assert!(!is_free_google_group_email("foo/bar@googlegroups.com"));
        assert_eq!(
            free_google_group_manage_url("foo/../bar@googlegroups.com"),
            "https://groups.google.com/my-groups"
        );
        assert_eq!(
            free_google_group_manage_url("foo?x=1@googlegroups.com"),
            "https://groups.google.com/my-groups"
        );
    }
}
