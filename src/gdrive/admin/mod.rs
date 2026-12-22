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
use std::collections::HashSet;

/// Zero-cost borrowed client for GCP IAM, Cloud Resource Manager, Org Group, and Shared Drive
/// permission administration APIs.
#[derive(Clone, Copy)]
pub struct GdriveAdminClient<'a> {
    #[allow(dead_code)]
    pub(in crate::gdrive) inner: &'a HubInner,
}

/// Sanitizes an arbitrary SA prefix into a valid GCP account_id prefix (`[a-z][a-z0-9-]*`, max 22 chars).
pub fn sanitize_sa_prefix(prefix: &str) -> String {
    let mut s: String = prefix
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    s = s.trim_matches('-').to_string();
    if s.is_empty()
        || !s
            .chars()
            .next()
            .map(|c| c.is_ascii_lowercase())
            .unwrap_or(false)
    {
        s = format!("sf-{}", s.trim_matches('-'));
        s = s.trim_matches('-').to_string();
    }
    if s.len() > 22 {
        s.truncate(22);
        s = s.trim_end_matches('-').to_string();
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
