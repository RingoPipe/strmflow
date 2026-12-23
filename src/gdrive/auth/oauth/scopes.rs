pub fn oauth_scope_for_mode(scope_mode: &str) -> &'static str {
    match scope_mode {
        "readwrite" => "https://www.googleapis.com/auth/drive",
        "gcp_sa_builder" => {
            "https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/userinfo.email"
        }
        "org_group_admin" => {
            "https://www.googleapis.com/auth/admin.directory.group https://www.googleapis.com/auth/apps.groups.settings https://www.googleapis.com/auth/cloud-identity.groups https://www.googleapis.com/auth/userinfo.email"
        }
        "full_admin_all" => {
            "https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/admin.directory.group https://www.googleapis.com/auth/apps.groups.settings https://www.googleapis.com/auth/cloud-identity.groups https://www.googleapis.com/auth/userinfo.email"
        }
        _ => "https://www.googleapis.com/auth/drive.readonly",
    }
}

/// Resolves final space-delimited Google OAuth2 scope string from either an explicit
/// `custom_scopes` list (used by composable re-authorization in Edit Account) or legacy `scope_mode`.
pub fn resolve_oauth_scopes(scope_mode: &str, custom_scopes: &[String]) -> String {
    let mut scopes: Vec<String> = Vec::new();
    for raw in custom_scopes {
        for tok in raw.split_whitespace() {
            let t = tok.trim();
            if t.is_empty() {
                continue;
            }
            if !scopes.iter().any(|s| s.eq_ignore_ascii_case(t)) {
                scopes.push(t.to_string());
            }
        }
    }
    if !scopes.is_empty() {
        const EMAIL_SCOPE: &str = "https://www.googleapis.com/auth/userinfo.email";
        if !scopes.iter().any(|s| s.eq_ignore_ascii_case(EMAIL_SCOPE)) {
            scopes.push(EMAIL_SCOPE.to_string());
        }
        return scopes.join(" ");
    }
    oauth_scope_for_mode(scope_mode).to_string()
}
