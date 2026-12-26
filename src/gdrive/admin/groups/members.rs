use super::super::{validate_email_identifier, GdriveAdminClient};
use super::helpers::{
    encode_path_segment, extract_next_page_token, validate_cloud_identity_resource_name,
};
use crate::models::GoogleAccount;
use anyhow::Result;
use serde_json::json;

impl GdriveAdminClient<'_> {
    /// Lists all direct member emails of an org group (Admin Directory API with Cloud Identity fallback).
    pub async fn org_list_group_members(
        &self,
        acc: &GoogleAccount,
        group_email: &str,
    ) -> Result<Vec<String>> {
        let ge = validate_email_identifier(group_email, "群组邮箱")?;
        let encoded_ge = encode_path_segment(ge);
        let url = self
            .inner
            .admin_directory_v1_url(&format!("/groups/{}/members", encoded_ge));
        let mut out = Vec::new();
        let mut pt = String::new();
        let mut admin_ok = true;
        for _ in 0..20 {
            let mut q = vec![("maxResults", "200".to_string())];
            if !pt.is_empty() {
                q.push(("pageToken", pt.clone()));
            }
            match self.inner.get_json_with_retry(acc, &url, &q).await {
                Ok(val) => {
                    if let Some(arr) = val.get("members").and_then(|v| v.as_array()) {
                        for m in arr {
                            if let Some(em) = m.get("email").and_then(|v| v.as_str()) {
                                out.push(em.trim().to_string());
                            }
                        }
                    }
                    pt = extract_next_page_token(&val);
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
        let Some(rname) = self.lookup_cloud_identity_group_name(acc, ge).await? else {
            return Ok(Vec::new());
        };
        let safe_rname = validate_cloud_identity_resource_name(&rname)?;
        self.list_cloud_identity_members(acc, safe_rname).await
    }

    async fn list_cloud_identity_members(
        &self,
        acc: &GoogleAccount,
        group_resource_name: &str,
    ) -> Result<Vec<String>> {
        let safe_rname = validate_cloud_identity_resource_name(group_resource_name)?;
        let ci_url = self
            .inner
            .cloud_identity_v1_url(&format!("/{}/memberships", safe_rname));
        let mut ci_out = Vec::new();
        let mut ci_pt = String::new();
        for _ in 0..20 {
            let mut q = vec![("pageSize", "200".to_string())];
            if !ci_pt.is_empty() {
                q.push(("pageToken", ci_pt.clone()));
            }
            let val = self.inner.get_json_with_retry(acc, &ci_url, &q).await?;
            if let Some(arr) = val.get("memberships").and_then(|v| v.as_array()) {
                for m in arr {
                    if let Some(em) = m.pointer("/preferredMemberKey/id").and_then(|v| v.as_str()) {
                        ci_out.push(em.trim().to_string());
                    }
                }
            }
            ci_pt = extract_next_page_token(&val);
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
        let ge = validate_email_identifier(group_email, "群组邮箱")?;
        let me = validate_email_identifier(member_email, "成员邮箱")?;
        let encoded_ge = encode_path_segment(ge);
        let encoded_me = encode_path_segment(me);
        let url = self
            .inner
            .admin_directory_v1_url(&format!("/groups/{}/members/{}", encoded_ge, encoded_me));
        match self.inner.delete_generic_with_retry(acc, &url, &[]).await {
            Ok(()) => Ok(()),
            Err(e) => {
                // Fallback to Cloud Identity lookup + delete membership
                if let Ok(Some(rname)) = self.lookup_cloud_identity_group_name(acc, ge).await {
                    if let Ok(safe_rname) = validate_cloud_identity_resource_name(&rname) {
                        let mlookup_url = self
                            .inner
                            .cloud_identity_v1_url(&format!("/{}/memberships:lookup", safe_rname));
                        if let Ok(mval) = self
                            .inner
                            .get_json_with_retry(
                                acc,
                                &mlookup_url,
                                &[("memberKey.id", me.to_string())],
                            )
                            .await
                        {
                            if let Some(mname) = mval.get("name").and_then(|v| v.as_str()) {
                                let safe_mname = validate_cloud_identity_resource_name(mname)?;
                                let del_url = self
                                    .inner
                                    .cloud_identity_v1_url(&format!("/{}", safe_mname));
                                return self
                                    .inner
                                    .delete_generic_with_retry(acc, &del_url, &[])
                                    .await;
                            }
                        }
                    }
                }
                Err(e)
            }
        }
    }

    /// Adds `member_email` into org group `group_email`. Returns `Ok(true)` if newly added, `Ok(false)` if already a member.
    pub async fn org_add_group_member(
        &self,
        acc: &GoogleAccount,
        group_email: &str,
        ci_group_resource: Option<&str>,
        member_email: &str,
    ) -> Result<bool> {
        let ge = validate_email_identifier(group_email, "群组邮箱")?;
        let me = validate_email_identifier(member_email, "成员邮箱")?;

        // Path A: Cloud Identity Groups API if we have a valid `groups/...` resource name
        if let Some(res_name) = ci_group_resource.filter(|s| s.starts_with("groups/")) {
            let safe_res = validate_cloud_identity_resource_name(res_name)?;
            return self.add_cloud_identity_member(acc, safe_res, me).await;
        }

        // Path B: Admin SDK Directory API
        let url = self
            .inner
            .admin_directory_v1_url(&format!("/groups/{}/members", encode_path_segment(ge)));
        let body = json!({
            "email": me,
            "role": "MEMBER",
        });
        match self.inner.post_json_with_retry(acc, &url, &[], &body).await {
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
                if let Ok(Some(rname)) = self.lookup_cloud_identity_group_name(acc, ge).await {
                    let safe_rname = validate_cloud_identity_resource_name(&rname)?;
                    return self.add_cloud_identity_member(acc, safe_rname, me).await;
                }
                Err(e)
            }
        }
    }

    async fn add_cloud_identity_member(
        &self,
        acc: &GoogleAccount,
        group_resource_name: &str,
        member_email: &str,
    ) -> Result<bool> {
        let safe_rname = validate_cloud_identity_resource_name(group_resource_name)?;
        let url = self
            .inner
            .cloud_identity_v1_url(&format!("/{}/memberships", safe_rname));
        let body = json!({
            "preferredMemberKey": { "id": member_email },
            "roles": [{ "name": "MEMBER" }],
        });
        match self.inner.post_json_with_retry(acc, &url, &[], &body).await {
            Ok(_) => Ok(true),
            Err(e) => {
                let msg = e.to_string();
                if msg.contains("HTTP 409") || msg.contains("ALREADY_EXISTS") {
                    return Ok(false);
                }
                Err(e)
            }
        }
    }
}
