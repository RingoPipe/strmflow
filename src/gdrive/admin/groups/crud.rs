use super::super::{validate_email_identifier, GdriveAdminClient};
use super::helpers::{
    encode_path_segment, extract_next_page_token, parse_org_group_brief,
    validate_cloud_identity_resource_name,
};
use crate::models::{GoogleAccount, OrgGroupBrief};
use anyhow::{anyhow, Context, Result};
use serde_json::json;
use std::time::Duration;

impl GdriveAdminClient<'_> {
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
            let url = self.inner.admin_directory_v1_url("/groups");
            let val = self.inner.get_json_with_retry(acc, &url, &q).await?;
            if let Some(arr) = val.get("groups").and_then(|v| v.as_array()) {
                for g in arr {
                    if let Some(brief) = parse_org_group_brief(g) {
                        out.push(brief);
                    }
                }
            }
            pt = extract_next_page_token(&val);
            if pt.is_empty() {
                break;
            }
        }
        Ok(out)
    }

    /// Deletes an entire org group (Admin Directory API with Cloud Identity fallback).
    pub async fn org_delete_group(&self, acc: &GoogleAccount, group_email: &str) -> Result<()> {
        let ge = validate_email_identifier(group_email, "群组邮箱")?;
        let encoded_ge = encode_path_segment(ge);
        let url = self
            .inner
            .admin_directory_v1_url(&format!("/groups/{}", encoded_ge));
        match self.inner.delete_generic_with_retry(acc, &url, &[]).await {
            Ok(()) => Ok(()),
            Err(e) => {
                if let Ok(Some(rname)) = self.lookup_cloud_identity_group_name(acc, ge).await {
                    let safe_rname = validate_cloud_identity_resource_name(&rname)?;
                    let del_url = self
                        .inner
                        .cloud_identity_v1_url(&format!("/{}", safe_rname));
                    return self
                        .inner
                        .delete_generic_with_retry(acc, &del_url, &[])
                        .await;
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
        let ge = validate_email_identifier(group_email, "群组邮箱")?;
        let encoded_ge = encode_path_segment(ge);
        let admin_get = self
            .inner
            .admin_directory_v1_url(&format!("/groups/{}", encoded_ge));
        match self.inner.get_json_with_retry(acc, &admin_get, &[]).await {
            Ok(_) => {
                // Best-effort ensure allowExternalMembers = true via Groups Settings API
                self.enable_external_members_best_effort(acc, &encoded_ge)
                    .await;
                return Ok("admin_directory".to_string());
            }
            Err(e) => {
                let msg = e.to_string();
                if msg.contains("HTTP 404") && create_if_missing {
                    let create_url = self.inner.admin_directory_v1_url("/groups");
                    let create_res = self
                        .inner
                        .post_json_with_retry(
                            acc,
                            &create_url,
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
                        self.enable_external_members_best_effort(acc, &encoded_ge)
                            .await;
                        return Ok("admin_directory_created".to_string());
                    }
                }
            }
        }

        // Fallback: Cloud Identity Groups API lookup
        let res_name = self
            .lookup_cloud_identity_group_name(acc, ge)
            .await
            .with_context(|| {
                format!(
                    "无法通过 Admin Directory 或 Cloud Identity API 访问群组 '{}'（请确认该账号为 Cloud Identity / Workspace 管理员并已在管理后台开启允许外部成员）",
                    ge
                )
            })?
            .ok_or_else(|| anyhow!("Cloud Identity 未返回群组 resource name"))?;
        Ok(validate_cloud_identity_resource_name(&res_name)?.to_string())
    }
}
