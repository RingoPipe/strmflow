mod gcp;
mod groups;
mod iam;
mod permissions;

pub use gcp::{
    extract_gcp_project_from_sa_email, free_google_group_manage_url, is_free_google_group_email,
    is_user_managed_sa_email, sanitize_gcp_project_display_name,
};

use super::HubInner;
use crate::models::DrivePermissionBrief;
use anyhow::{bail, Result};
use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};
use std::collections::HashSet;

const ADMIN_PATH_SEGMENT_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'&')
    .add(b'+')
    .add(b'/')
    .add(b':')
    .add(b';')
    .add(b'<')
    .add(b'=')
    .add(b'>')
    .add(b'?')
    .add(b'@')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');

pub(super) fn encode_admin_path_segment(raw: &str) -> String {
    utf8_percent_encode(raw, ADMIN_PATH_SEGMENT_ENCODE_SET).to_string()
}

pub(super) fn validate_gcp_project_id(project_id: &str) -> Result<&str> {
    let pid = project_id.trim();
    if pid.is_empty()
        || pid.len() > 63
        || !pid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        bail!("无效的 GCP project_id");
    }
    Ok(pid)
}

pub(super) fn validate_gcp_service_name(service_name: &str) -> Result<&str> {
    let svc = service_name.trim();
    if svc.is_empty()
        || svc.len() > 128
        || svc.contains("..")
        || !svc
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        bail!("无效的 GCP 服务名称");
    }
    Ok(svc)
}

pub(super) fn validate_gcp_operation_name(op_name: &str) -> Result<&str> {
    let trimmed = op_name.trim().trim_start_matches('/');
    if trimmed.is_empty() || trimmed.len() > 256 {
        bail!("无效的 GCP 异步操作名称");
    }
    for seg in trimmed.split('/') {
        if seg.is_empty()
            || seg == "."
            || seg == ".."
            || !seg
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b':'))
        {
            bail!("无效的 GCP 异步操作路径");
        }
    }
    Ok(trimmed)
}

pub(super) fn validate_drive_or_perm_id<'a>(raw: &'a str, label: &str) -> Result<&'a str> {
    if raw.bytes().any(|b| b.is_ascii_control()) {
        bail!("无效的 {}", label);
    }
    let id = raw.trim();
    if id.is_empty()
        || id == "."
        || id == ".."
        || id.contains("..")
        || id
            .bytes()
            .any(|b| b.is_ascii_whitespace() || matches!(b, b'/' | b'\\' | b'?' | b'#' | b'%'))
    {
        bail!("无效的 {}", label);
    }
    Ok(id)
}

pub(super) fn validate_email_identifier<'a>(raw: &'a str, label: &str) -> Result<&'a str> {
    if raw.bytes().any(|b| b.is_ascii_control()) {
        bail!("无效的 {}", label);
    }
    let em = raw.trim();
    let Some((local, domain)) = em.split_once('@') else {
        bail!("无效的 {}", label);
    };
    if local.is_empty()
        || domain.is_empty()
        || domain.contains('@')
        || em
            .bytes()
            .any(|b| b.is_ascii_whitespace() || matches!(b, b'/' | b'\\' | b'?' | b'#'))
    {
        bail!("无效的 {}", label);
    }
    Ok(em)
}

/// Zero-cost borrowed client for GCP IAM, Cloud Resource Manager, Org Group, and Shared Drive
/// permission administration APIs.
#[derive(Clone, Copy)]
pub struct GdriveAdminClient<'a> {
    pub(in crate::gdrive) inner: &'a HubInner,
}

/// Sanitizes an arbitrary SA prefix into a valid GCP account_id prefix (`[a-z][a-z0-9-]*`, max 22 chars).
pub fn sanitize_sa_prefix(prefix: &str) -> String {
    let mut s = String::with_capacity(prefix.len().min(22));
    let mut prev_dash = false;
    for ch in prefix.trim().chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_lowercase() || lower.is_ascii_digit() {
            s.push(lower);
            prev_dash = false;
        } else if !prev_dash && !s.is_empty() {
            s.push('-');
            prev_dash = true;
        }
    }
    while s.ends_with('-') {
        s.pop();
    }
    if !s.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
        s = format!("sf-{}", s.trim_matches('-'));
        while s.ends_with('-') {
            s.pop();
        }
    }
    if s.len() > 22 {
        s.truncate(22);
        while s.ends_with('-') {
            s.pop();
        }
    }
    if s.len() < 3 {
        s = "strmflow-sa".to_string();
    }
    s
}

/// Plans `count` non-colliding GCP Service Account IDs (`6..=30` chars) avoiding existing emails in project.
pub fn plan_next_sa_ids(
    prefix: &str,
    count: usize,
    existing_emails: &HashSet<String>,
) -> Vec<String> {
    let base = sanitize_sa_prefix(prefix);
    let existing_locals: HashSet<String> = existing_emails
        .iter()
        .map(|e| e.split('@').next().unwrap_or(e).to_lowercase())
        .collect();
    let mut out = Vec::with_capacity(count);
    let mut seq = 1usize;
    while out.len() < count && seq < 10_000 {
        let cand = format!("{}-{:02}", base, seq);
        seq += 1;
        if cand.len() < 6 || cand.len() > 30 {
            continue;
        }
        if !existing_locals.contains(&cand) {
            out.push(cand);
        }
    }
    out
}

/// Checks whether adding `new_unique_count` direct members fits inside Google's 600-member Shared Drive cap.
pub fn check_drive_member_headroom(
    current_members: usize,
    new_unique_count: usize,
    safe_limit: usize,
) -> Result<usize> {
    let projected = current_members.saturating_add(new_unique_count);
    if projected > safe_limit {
        bail!(
            "目标共享盘当前已有 {} 名成员，新增 {} 个后将达 {}（超过安全上限 {} / Google 600 硬上限），请改用「群组模式」仅占 1 个名额或先清理旧成员",
            current_members,
            new_unique_count,
            projected,
            safe_limit
        );
    }
    Ok(safe_limit.saturating_sub(projected))
}

/// Filters existing Drive permissions to ONLY those strictly matching `target_emails` (case-insensitive).
pub fn match_permissions_for_revoke(
    perms: &[DrivePermissionBrief],
    target_emails: &HashSet<String>,
) -> Vec<DrivePermissionBrief> {
    let lowered: HashSet<String> = target_emails
        .iter()
        .map(|e| e.trim().to_lowercase())
        .filter(|e| !e.is_empty())
        .collect();
    perms
        .iter()
        .filter(|p| {
            let em = p.email_address.trim().to_lowercase();
            !em.is_empty() && lowered.contains(&em)
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_sa_prefix_handles_special_chars_digits_and_bounds() {
        assert_eq!(sanitize_sa_prefix("  My__SA--Pool  "), "my-sa-pool");
        assert_eq!(sanitize_sa_prefix("123-bot"), "sf-123-bot");
        assert_eq!(sanitize_sa_prefix("!!!"), "strmflow-sa");
        assert_eq!(sanitize_sa_prefix("a"), "strmflow-sa");
        assert_eq!(sanitize_sa_prefix("ab"), "strmflow-sa");
        assert_eq!(sanitize_sa_prefix("abc"), "abc");

        let long = sanitize_sa_prefix("abcdefghijklmnopqrstuvwxyz-extra");
        assert!(long.len() <= 22);
        assert!(!long.ends_with('-'));
        assert!(long.starts_with('a'));
    }

    #[test]
    fn test_plan_next_sa_ids_skips_existing_case_insensitively() {
        let existing: HashSet<String> = [
            "MY-POOL-01@proj.iam.gserviceaccount.com".to_string(),
            "my-pool-03@other.iam.gserviceaccount.com".to_string(),
        ]
        .into_iter()
        .collect();
        let planned = plan_next_sa_ids("My_Pool", 3, &existing);
        assert_eq!(planned, vec!["my-pool-02", "my-pool-04", "my-pool-05"]);
        assert!(planned.iter().all(|id| (6..=30).contains(&id.len())));
    }

    #[test]
    fn test_check_drive_member_headroom_boundaries_and_overflow() {
        assert_eq!(check_drive_member_headroom(100, 50, 580).unwrap(), 430);
        assert_eq!(check_drive_member_headroom(580, 0, 580).unwrap(), 0);
        assert!(check_drive_member_headroom(580, 1, 580).is_err());
        assert!(check_drive_member_headroom(usize::MAX, 10, 580).is_err());
    }

    #[test]
    fn test_match_permissions_for_revoke_matches_case_insensitively_and_ignores_blanks() {
        let perms = vec![
            DrivePermissionBrief {
                id: "p1".to_string(),
                perm_type: "user".to_string(),
                role: "reader".to_string(),
                email_address: "  SA-1@proj.iam.gserviceaccount.com ".to_string(),
                display_name: "SA 1".to_string(),
            },
            DrivePermissionBrief {
                id: "p2".to_string(),
                perm_type: "user".to_string(),
                role: "reader".to_string(),
                email_address: String::new(),
                display_name: "Anyone".to_string(),
            },
            DrivePermissionBrief {
                id: "p3".to_string(),
                perm_type: "user".to_string(),
                role: "writer".to_string(),
                email_address: "keep@example.com".to_string(),
                display_name: "Keep".to_string(),
            },
        ];
        let targets: HashSet<String> = [
            "sa-1@proj.iam.gserviceaccount.com".to_string(),
            "   ".to_string(),
        ]
        .into_iter()
        .collect();

        let matched = match_permissions_for_revoke(&perms, &targets);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].id, "p1");
    }

    #[test]
    fn test_admin_identifier_validators_reject_traversal_and_query_injection() {
        assert_eq!(
            validate_gcp_project_id(" my-proj_123 ").unwrap(),
            "my-proj_123"
        );
        assert!(validate_gcp_project_id("").is_err());
        assert!(validate_gcp_project_id("../other").is_err());
        assert!(validate_gcp_project_id("proj?x=1").is_err());
        assert!(validate_gcp_project_id("proj#frag").is_err());

        assert_eq!(
            validate_gcp_service_name("drive.googleapis.com").unwrap(),
            "drive.googleapis.com"
        );
        assert!(validate_gcp_service_name("drive..googleapis.com").is_err());
        assert!(validate_gcp_service_name("drive/enable").is_err());

        assert_eq!(
            validate_gcp_operation_name("/operations/pc.12345").unwrap(),
            "operations/pc.12345"
        );
        assert!(validate_gcp_operation_name("operations/../projects/p1").is_err());
        assert!(validate_gcp_operation_name("operations/op?alt=json").is_err());

        assert_eq!(
            validate_drive_or_perm_id("0ADrive_1-a", "drive_id").unwrap(),
            "0ADrive_1-a"
        );
        assert!(validate_drive_or_perm_id("..", "drive_id").is_err());
        assert!(validate_drive_or_perm_id("drv/../../x", "drive_id").is_err());
        assert!(validate_drive_or_perm_id("drv%2f1", "drive_id").is_err());

        assert_eq!(
            validate_email_identifier(" sa-1@proj.iam.gserviceaccount.com ", "email").unwrap(),
            "sa-1@proj.iam.gserviceaccount.com"
        );
        assert!(validate_email_identifier("not-an-email", "email").is_err());
        assert!(validate_email_identifier("a/b@example.com", "email").is_err());
        assert!(validate_email_identifier("a@example.com?x=1", "email").is_err());
        assert_eq!(
            encode_admin_path_segment("a b+c@d.com"),
            "a%20b%2Bc%40d.com"
        );
    }
}
