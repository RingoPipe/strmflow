use super::{GoogleDriveHub, ParsedServiceAccountJson};
use crate::models::{DrivePermissionBrief, GcpProjectBrief, GoogleAccount, OrgGroupBrief};
use anyhow::{anyhow, bail, Context, Result};
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use serde_json::json;
use std::collections::HashSet;
use std::time::Duration;

impl GoogleDriveHub {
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
        let base = Self::sanitize_sa_prefix(prefix);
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

    pub async fn list_gcp_projects(&self, acc: &GoogleAccount) -> Result<Vec<GcpProjectBrief>> {
        let val = self
            .get_json_with_retry(
                acc,
                "https://cloudresourcemanager.googleapis.com/v1/projects",
                &[
                    ("filter", "lifecycleState:ACTIVE".to_string()),
                    ("pageSize", "100".to_string()),
                ],
            )
            .await?;
        let mut out = Vec::new();
        if let Some(arr) = val.get("projects").and_then(|v| v.as_array()) {
            for p in arr {
                let pid = p
                    .get("projectId")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                if pid.is_empty() {
                    continue;
                }
                out.push(GcpProjectBrief {
                    project_id: pid,
                    name: p
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    lifecycle_state: p
                        .get("lifecycleState")
                        .and_then(|v| v.as_str())
                        .unwrap_or("ACTIVE")
                        .to_string(),
                    existing_sa_count: None,
                    drive_api_enabled: None,
                });
            }
        }
        Ok(out)
    }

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
        if !Self::is_user_managed_sa_email(email) {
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

    pub async fn create_gcp_project(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        display_name: &str,
    ) -> Result<String> {
        let safe_name = Self::sanitize_gcp_project_display_name(display_name, project_id);
        let body = json!({
            "projectId": project_id,
            "name": safe_name,
        });
        let op = self
            .post_json_with_retry(
                acc,
                "https://cloudresourcemanager.googleapis.com/v1/projects",
                &[],
                &body,
            )
            .await?;
        if op.get("done").and_then(|v| v.as_bool()).unwrap_or(false) {
            return Ok(project_id.to_string());
        }
        let op_name = op
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        if !op_name.is_empty() {
            let poll_url = format!(
                "https://cloudresourcemanager.googleapis.com/v1/{}",
                op_name.trim_start_matches('/')
            );
            for _ in 0..25 {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let st = self.get_json_with_retry(acc, &poll_url, &[]).await?;
                if st.get("done").and_then(|v| v.as_bool()).unwrap_or(false) {
                    if let Some(err) = st.get("error") {
                        bail!("创建 GCP 项目失败: {}", err);
                    }
                    return Ok(project_id.to_string());
                }
            }
        }
        Ok(project_id.to_string())
    }

    pub async fn is_gcp_service_enabled(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        service_name: &str,
    ) -> Result<bool> {
        let url = format!(
            "https://serviceusage.googleapis.com/v1/projects/{}/services/{}",
            project_id, service_name
        );
        let val = self.get_json_with_retry(acc, &url, &[]).await?;
        Ok(val
            .get("state")
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case("ENABLED"))
            .unwrap_or(false))
    }

    pub async fn enable_gcp_service(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        service_name: &str,
    ) -> Result<()> {
        let url = format!(
            "https://serviceusage.googleapis.com/v1/projects/{}/services/{}:enable",
            project_id, service_name
        );
        let op = self
            .post_json_with_retry(acc, &url, &[], &json!({}))
            .await?;
        if op.get("done").and_then(|v| v.as_bool()).unwrap_or(false) {
            return Ok(());
        }
        if let Some(op_name) = op.get("name").and_then(|v| v.as_str()) {
            let poll_url = format!(
                "https://serviceusage.googleapis.com/v1/{}",
                op_name.trim_start_matches('/')
            );
            for _ in 0..20 {
                tokio::time::sleep(Duration::from_secs(2)).await;
                if let Ok(st) = self.get_json_with_retry(acc, &poll_url, &[]).await {
                    if st.get("done").and_then(|v| v.as_bool()).unwrap_or(false) {
                        if let Some(err) = st.get("error") {
                            bail!("启用 {} 失败: {}", service_name, err);
                        }
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    pub async fn list_project_service_accounts(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
    ) -> Result<Vec<String>> {
        let url = format!(
            "https://iam.googleapis.com/v1/projects/{}/serviceAccounts",
            project_id
        );
        let mut emails = Vec::new();
        let mut pt = String::new();
        for _ in 0..10 {
            let mut q = vec![("pageSize", "100".to_string())];
            if !pt.is_empty() {
                q.push(("pageToken", pt.clone()));
            }
            let val = self.get_json_with_retry(acc, &url, &q).await?;
            if let Some(arr) = val.get("accounts").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(em) = item.get("email").and_then(|v| v.as_str()) {
                        emails.push(em.to_string());
                    }
                }
            }
            pt = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if pt.is_empty() {
                break;
            }
        }
        Ok(emails)
    }

    pub async fn create_service_account(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        account_id: &str,
        display_name: &str,
    ) -> Result<String> {
        let url = format!(
            "https://iam.googleapis.com/v1/projects/{}/serviceAccounts",
            project_id
        );
        let body = json!({
            "accountId": account_id,
            "serviceAccount": {
                "displayName": display_name,
            }
        });
        let val = self.post_json_with_retry(acc, &url, &[], &body).await?;
        let email = val
            .get("email")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("{}@{}.iam.gserviceaccount.com", account_id, project_id));
        Ok(email)
    }

    pub async fn create_service_account_key(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        sa_email: &str,
    ) -> Result<ParsedServiceAccountJson> {
        let url = format!(
            "https://iam.googleapis.com/v1/projects/{}/serviceAccounts/{}/keys",
            project_id, sa_email
        );
        let body = json!({
            "privateKeyType": "TYPE_GOOGLE_CREDENTIALS_FILE",
            "keyAlgorithm": "KEY_ALG_RSA_2048",
        });
        let val = self.post_json_with_retry(acc, &url, &[], &body).await?;
        let b64 = val
            .get("privateKeyData")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("IAM 未返回 privateKeyData"))?;
        let raw_bytes = BASE64_STANDARD
            .decode(b64.trim())
            .context("Base64 解码 SA 私钥失败")?;
        let parsed: ParsedServiceAccountJson =
            serde_json::from_slice(&raw_bytes).context("解析 SA 私钥 JSON 失败")?;
        Ok(parsed)
    }

    /// Permanently deletes a user-created GCP Service Account (NEVER deletes the GCP project or system SAs).
    pub async fn delete_service_account(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        sa_email: &str,
    ) -> Result<()> {
        let em = sa_email.trim();
        let pid = project_id.trim();
        if pid.is_empty() || !Self::is_user_managed_sa_email(em) {
            bail!("安全拦截：拒绝删除非用户自建的 Service Account（{}）", em);
        }
        let encoded_em: String = url::form_urlencoded::byte_serialize(em.as_bytes()).collect();
        let url = format!(
            "https://iam.googleapis.com/v1/projects/{}/serviceAccounts/{}",
            pid, encoded_em
        );
        self.delete_generic_with_retry(acc, &url, &[]).await
    }

    /// Lists organization groups under `domain` (or `customer=my_customer` if `domain` is empty).
    pub async fn org_list_groups(
        &self,
        acc: &GoogleAccount,
        domain: &str,
    ) -> Result<Vec<OrgGroupBrief>> {
        let mut out = Vec::new();
        let mut pt = String::new();
        let dom = domain.trim();
        for _ in 0..10 {
            let mut q = vec![("maxResults", "100".to_string())];
            if !dom.is_empty() {
                q.push(("domain", dom.to_string()));
            } else {
                q.push(("customer", "my_customer".to_string()));
            }
            if !pt.is_empty() {
                q.push(("pageToken", pt.clone()));
            }
            let val = self
                .get_json_with_retry(
                    acc,
                    "https://admin.googleapis.com/admin/directory/v1/groups",
                    &q,
                )
                .await?;
            if let Some(arr) = val.get("groups").and_then(|v| v.as_array()) {
                for g in arr {
                    let email = g
                        .get("email")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    if email.is_empty() {
                        continue;
                    }
                    let name = g
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or(&email)
                        .to_string();
                    let count = g.get("directMembersCount").and_then(|v| {
                        v.as_str()
                            .and_then(|s| s.parse::<usize>().ok())
                            .or_else(|| v.as_u64().map(|n| n as usize))
                    });
                    out.push(OrgGroupBrief {
                        email,
                        name,
                        direct_members_count: count,
                    });
                }
            }
            pt = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if pt.is_empty() {
                break;
            }
        }
        Ok(out)
    }

    /// Lists all direct member emails of an org group (Admin Directory API with Cloud Identity fallback).
    pub async fn org_list_group_members(
        &self,
        acc: &GoogleAccount,
        group_email: &str,
    ) -> Result<Vec<String>> {
        let ge = group_email.trim();
        let encoded_ge: String = url::form_urlencoded::byte_serialize(ge.as_bytes()).collect();
        let url = format!(
            "https://admin.googleapis.com/admin/directory/v1/groups/{}/members",
            encoded_ge
        );
        let mut out = Vec::new();
        let mut pt = String::new();
        let mut admin_ok = true;
        for _ in 0..20 {
            let mut q = vec![("maxResults", "200".to_string())];
            if !pt.is_empty() {
                q.push(("pageToken", pt.clone()));
            }
            match self.get_json_with_retry(acc, &url, &q).await {
                Ok(val) => {
                    if let Some(arr) = val.get("members").and_then(|v| v.as_array()) {
                        for m in arr {
                            if let Some(em) = m.get("email").and_then(|v| v.as_str()) {
                                out.push(em.trim().to_string());
                            }
                        }
                    }
                    pt = val
                        .get("nextPageToken")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    if pt.is_empty() {
                        break;
                    }
                }
                Err(e) => {
                    let msg = e.to_string();
                    if msg.contains("HTTP 404") {
                        return Ok(Vec::new());
                    }
                    admin_ok = false;
                    break;
                }
            }
        }
        if admin_ok {
            return Ok(out);
        }

        // Cloud Identity fallback
        let lookup = self
            .get_json_with_retry(
                acc,
                "https://cloudidentity.googleapis.com/v1/groups:lookup",
                &[("groupKey.id", ge.to_string())],
            )
            .await?;
        let Some(rname) = lookup.get("name").and_then(|v| v.as_str()) else {
            return Ok(Vec::new());
        };
        let ci_url = format!(
            "https://cloudidentity.googleapis.com/v1/{}/memberships",
            rname
        );
        let mut ci_out = Vec::new();
        let mut ci_pt = String::new();
        for _ in 0..20 {
            let mut q = vec![("pageSize", "200".to_string())];
            if !ci_pt.is_empty() {
                q.push(("pageToken", ci_pt.clone()));
            }
            let val = self.get_json_with_retry(acc, &ci_url, &q).await?;
            if let Some(arr) = val.get("memberships").and_then(|v| v.as_array()) {
                for m in arr {
                    if let Some(em) = m.pointer("/preferredMemberKey/id").and_then(|v| v.as_str()) {
                        ci_out.push(em.trim().to_string());
                    }
                }
            }
            ci_pt = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if ci_pt.is_empty() {
                break;
            }
        }
        Ok(ci_out)
    }

    /// Removes `member_email` from org group `group_email` (Admin Directory API with Cloud Identity fallback).
    pub async fn org_remove_group_member(
        &self,
        acc: &GoogleAccount,
        group_email: &str,
        member_email: &str,
    ) -> Result<()> {
        let ge = group_email.trim();
        let me = member_email.trim();
        let encoded_ge: String = url::form_urlencoded::byte_serialize(ge.as_bytes()).collect();
        let encoded_me: String = url::form_urlencoded::byte_serialize(me.as_bytes()).collect();
        let url = format!(
            "https://admin.googleapis.com/admin/directory/v1/groups/{}/members/{}",
            encoded_ge, encoded_me
        );
        match self.delete_generic_with_retry(acc, &url, &[]).await {
            Ok(()) => Ok(()),
            Err(e) => {
                // Fallback to Cloud Identity lookup + delete membership
                if let Ok(lookup) = self
                    .get_json_with_retry(
                        acc,
                        "https://cloudidentity.googleapis.com/v1/groups:lookup",
                        &[("groupKey.id", ge.to_string())],
                    )
                    .await
                {
                    if let Some(rname) = lookup.get("name").and_then(|v| v.as_str()) {
                        let mlookup_url = format!(
                            "https://cloudidentity.googleapis.com/v1/{}/memberships:lookup",
                            rname
                        );
                        if let Ok(mval) = self
                            .get_json_with_retry(
                                acc,
                                &mlookup_url,
                                &[("memberKey.id", me.to_string())],
                            )
                            .await
                        {
                            if let Some(mname) = mval.get("name").and_then(|v| v.as_str()) {
                                let del_url =
                                    format!("https://cloudidentity.googleapis.com/v1/{}", mname);
                                return self.delete_generic_with_retry(acc, &del_url, &[]).await;
                            }
                        }
                    }
                }
                Err(e)
            }
        }
    }

    /// Deletes an entire org group (Admin Directory API with Cloud Identity fallback).
    pub async fn org_delete_group(&self, acc: &GoogleAccount, group_email: &str) -> Result<()> {
        let ge = group_email.trim();
        let encoded_ge: String = url::form_urlencoded::byte_serialize(ge.as_bytes()).collect();
        let url = format!(
            "https://admin.googleapis.com/admin/directory/v1/groups/{}",
            encoded_ge
        );
        match self.delete_generic_with_retry(acc, &url, &[]).await {
            Ok(()) => Ok(()),
            Err(e) => {
                if let Ok(lookup) = self
                    .get_json_with_retry(
                        acc,
                        "https://cloudidentity.googleapis.com/v1/groups:lookup",
                        &[("groupKey.id", ge.to_string())],
                    )
                    .await
                {
                    if let Some(rname) = lookup.get("name").and_then(|v| v.as_str()) {
                        let del_url = format!("https://cloudidentity.googleapis.com/v1/{}", rname);
                        return self.delete_generic_with_retry(acc, &del_url, &[]).await;
                    }
                }
                Err(e)
            }
        }
    }

    /// Ensures an Org Google Group exists (if `create_if_missing`) and attempts to enable `allowExternalMembers`.
    /// Tries Admin SDK Directory API first, then Cloud Identity Groups lookup fallback.
    pub async fn org_ensure_group(
        &self,
        acc: &GoogleAccount,
        group_email: &str,
        group_name: &str,
        create_if_missing: bool,
    ) -> Result<String> {
        let ge = group_email.trim();
        let admin_get = format!(
            "https://admin.googleapis.com/admin/directory/v1/groups/{}",
            url::form_urlencoded::byte_serialize(ge.as_bytes()).collect::<String>()
        );
        match self.get_json_with_retry(acc, &admin_get, &[]).await {
            Ok(_) => {
                // Best-effort ensure allowExternalMembers = true via Groups Settings API
                let settings_url = format!(
                    "https://www.googleapis.com/groups/v1/groups/{}",
                    url::form_urlencoded::byte_serialize(ge.as_bytes()).collect::<String>()
                );
                let _ = self
                    .patch_json_generic_with_retry(
                        acc,
                        &settings_url,
                        &[],
                        &json!({ "allowExternalMembers": "true" }),
                    )
                    .await;
                return Ok("admin_directory".to_string());
            }
            Err(e) => {
                let msg = e.to_string();
                if msg.contains("HTTP 404") && create_if_missing {
                    let create_res = self
                        .post_json_with_retry(
                            acc,
                            "https://admin.googleapis.com/admin/directory/v1/groups",
                            &[],
                            &json!({
                                "email": ge,
                                "name": if group_name.trim().is_empty() { ge } else { group_name.trim() },
                                "description": "Managed by StrmFlow Auto SA Pool",
                            }),
                        )
                        .await;
                    if create_res.is_ok() {
                        tokio::time::sleep(Duration::from_millis(1200)).await;
                        let settings_url = format!(
                            "https://www.googleapis.com/groups/v1/groups/{}",
                            url::form_urlencoded::byte_serialize(ge.as_bytes()).collect::<String>()
                        );
                        let _ = self
                            .patch_json_generic_with_retry(
                                acc,
                                &settings_url,
                                &[],
                                &json!({ "allowExternalMembers": "true" }),
                            )
                            .await;
                        return Ok("admin_directory_created".to_string());
                    }
                }
            }
        }

        // Fallback: Cloud Identity Groups API lookup
        let lookup = self
            .get_json_with_retry(
                acc,
                "https://cloudidentity.googleapis.com/v1/groups:lookup",
                &[("groupKey.id", ge.to_string())],
            )
            .await
            .with_context(|| {
                format!(
                    "无法通过 Admin Directory 或 Cloud Identity API 访问群组 '{}'（请确认该账号为 Cloud Identity / Workspace 管理员并已在管理后台开启允许外部成员）",
                    ge
                )
            })?;
        let res_name = lookup
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("Cloud Identity 未返回群组 resource name"))?;
        Ok(res_name.to_string())
    }

    /// Adds `member_email` into org group `group_email`. Returns `Ok(true)` if newly added, `Ok(false)` if already a member.
    pub async fn org_add_group_member(
        &self,
        acc: &GoogleAccount,
        group_email: &str,
        ci_group_resource: Option<&str>,
        member_email: &str,
    ) -> Result<bool> {
        let ge = group_email.trim();
        let me = member_email.trim();

        // Path A: Cloud Identity Groups API if we have a `groups/...` resource name
        if let Some(res_name) = ci_group_resource.filter(|s| s.starts_with("groups/")) {
            let url = format!(
                "https://cloudidentity.googleapis.com/v1/{}/memberships",
                res_name
            );
            let body = json!({
                "preferredMemberKey": { "id": me },
                "roles": [{ "name": "MEMBER" }],
            });
            match self.post_json_with_retry(acc, &url, &[], &body).await {
                Ok(_) => return Ok(true),
                Err(e) => {
                    let msg = e.to_string();
                    if msg.contains("HTTP 409") || msg.contains("ALREADY_EXISTS") {
                        return Ok(false);
                    }
                    return Err(e);
                }
            }
        }

        // Path B: Admin SDK Directory API
        let url = format!(
            "https://admin.googleapis.com/admin/directory/v1/groups/{}/members",
            url::form_urlencoded::byte_serialize(ge.as_bytes()).collect::<String>()
        );
        let body = json!({
            "email": me,
            "role": "MEMBER",
        });
        match self.post_json_with_retry(acc, &url, &[], &body).await {
            Ok(_) => Ok(true),
            Err(e) => {
                let msg = e.to_string();
                if msg.contains("HTTP 409")
                    || msg.contains("Member already exists")
                    || msg.contains("duplicate")
                {
                    return Ok(false);
                }
                // Fallback to Cloud Identity lookup + add on 403/404 API-not-enabled
                if let Ok(lookup) = self
                    .get_json_with_retry(
                        acc,
                        "https://cloudidentity.googleapis.com/v1/groups:lookup",
                        &[("groupKey.id", ge.to_string())],
                    )
                    .await
                {
                    if let Some(rname) = lookup.get("name").and_then(|v| v.as_str()) {
                        let ci_url = format!(
                            "https://cloudidentity.googleapis.com/v1/{}/memberships",
                            rname
                        );
                        let ci_body = json!({
                            "preferredMemberKey": { "id": me },
                            "roles": [{ "name": "MEMBER" }],
                        });
                        match self.post_json_with_retry(acc, &ci_url, &[], &ci_body).await {
                            Ok(_) => return Ok(true),
                            Err(e2) => {
                                let m2 = e2.to_string();
                                if m2.contains("HTTP 409") || m2.contains("ALREADY_EXISTS") {
                                    return Ok(false);
                                }
                                return Err(e2);
                            }
                        }
                    }
                }
                Err(e)
            }
        }
    }

    pub async fn get_drive_admin_meta(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
    ) -> Result<(bool, bool)> {
        let url = format!("https://www.googleapis.com/drive/v3/drives/{}", drive_id);
        let val = self
            .get_json_with_retry(
                acc,
                &url,
                &[("fields", "id,name,restrictions,capabilities".to_string())],
            )
            .await?;
        let can_manage = val
            .pointer("/capabilities/canManageMembers")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let domain_only = val
            .pointer("/restrictions/domainUsersOnly")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        Ok((can_manage, domain_only))
    }

    pub async fn list_drive_permissions(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
    ) -> Result<Vec<DrivePermissionBrief>> {
        let url = format!(
            "https://www.googleapis.com/drive/v3/files/{}/permissions",
            drive_id
        );
        let mut out = Vec::new();
        let mut pt = String::new();
        for _ in 0..20 {
            let mut q = vec![
                ("supportsAllDrives", "true".to_string()),
                ("pageSize", "100".to_string()),
                (
                    "fields",
                    "nextPageToken,permissions(id,type,role,emailAddress,displayName)".to_string(),
                ),
            ];
            if !pt.is_empty() {
                q.push(("pageToken", pt.clone()));
            }
            let val = self.get_json_with_retry(acc, &url, &q).await?;
            if let Some(arr) = val.get("permissions").and_then(|v| v.as_array()) {
                for p in arr {
                    let id = p
                        .get("id")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    if id.is_empty() {
                        continue;
                    }
                    out.push(DrivePermissionBrief {
                        id,
                        perm_type: p
                            .get("type")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        role: p
                            .get("role")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        email_address: p
                            .get("emailAddress")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        display_name: p
                            .get("displayName")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                    });
                }
            }
            pt = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if pt.is_empty() {
                break;
            }
        }
        Ok(out)
    }

    pub async fn create_drive_permission(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        perm_type: &str,
        email: &str,
        role: &str,
    ) -> Result<()> {
        let url = format!(
            "https://www.googleapis.com/drive/v3/files/{}/permissions",
            drive_id
        );
        let q = vec![
            ("supportsAllDrives", "true".to_string()),
            ("sendNotificationEmail", "false".to_string()),
        ];
        let body = json!({
            "type": perm_type,
            "role": role,
            "emailAddress": email.trim(),
        });
        let _ = self.post_json_with_retry(acc, &url, &q, &body).await?;
        Ok(())
    }

    pub async fn update_drive_permission(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        perm_id: &str,
        role: &str,
    ) -> Result<()> {
        let url = format!(
            "https://www.googleapis.com/drive/v3/files/{}/permissions/{}",
            drive_id, perm_id
        );
        let q = vec![("supportsAllDrives", "true".to_string())];
        let body = json!({ "role": role });
        let _ = self
            .patch_json_generic_with_retry(acc, &url, &q, &body)
            .await?;
        Ok(())
    }

    pub async fn delete_drive_permission(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        perm_id: &str,
    ) -> Result<()> {
        let url = format!(
            "https://www.googleapis.com/drive/v3/files/{}/permissions/{}",
            drive_id, perm_id
        );
        let q = vec![("supportsAllDrives", "true".to_string())];
        self.delete_generic_with_retry(acc, &url, &q).await
    }
}
