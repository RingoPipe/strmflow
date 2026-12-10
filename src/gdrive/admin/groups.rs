use super::super::GoogleDriveHub;
use crate::models::{GoogleAccount, OrgGroupBrief};
use anyhow::{anyhow, Context, Result};
use serde_json::json;
use std::time::Duration;

impl GoogleDriveHub {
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
}
