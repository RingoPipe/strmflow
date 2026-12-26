use super::super::{encode_admin_path_segment, GdriveAdminClient};
use crate::models::{GoogleAccount, OrgGroupBrief};
use anyhow::{bail, Result};
use serde_json::{json, Value};

pub(super) fn encode_path_segment(raw: &str) -> String {
    encode_admin_path_segment(raw)
}

pub(super) fn validate_cloud_identity_resource_name(raw: &str) -> Result<&str> {
    let trimmed = raw.trim().trim_start_matches('/');
    if !trimmed.starts_with("groups/") || trimmed.len() > 256 {
        bail!("无效的 Cloud Identity 资源路径");
    }
    let segments: Vec<&str> = trimmed.split('/').collect();
    let valid_shape = segments.len() == 2 || (segments.len() == 4 && segments[2] == "memberships");
    if !valid_shape {
        bail!("无效的 Cloud Identity 资源路径结构");
    }
    for seg in segments {
        if seg.is_empty()
            || seg == "."
            || seg == ".."
            || !seg
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            bail!("无效的 Cloud Identity 资源标识");
        }
    }
    Ok(trimmed)
}

pub(super) fn extract_next_page_token(val: &Value) -> String {
    val.get("nextPageToken")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string()
}

pub(super) fn parse_org_group_brief(g: &Value) -> Option<OrgGroupBrief> {
    let email = g
        .get("email")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    if email.is_empty() {
        return None;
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
    Some(OrgGroupBrief {
        email,
        name,
        direct_members_count: count,
    })
}

impl GdriveAdminClient<'_> {
    pub(super) async fn lookup_cloud_identity_group_name(
        &self,
        acc: &GoogleAccount,
        group_email: &str,
    ) -> Result<Option<String>> {
        let lookup_url = self.inner.cloud_identity_v1_url("/groups:lookup");
        let lookup = self
            .inner
            .get_json_with_retry(
                acc,
                &lookup_url,
                &[("groupKey.id", group_email.to_string())],
            )
            .await?;
        Ok(lookup
            .get("name")
            .and_then(|v| v.as_str())
            .map(ToString::to_string))
    }

    pub(super) async fn enable_external_members_best_effort(
        &self,
        acc: &GoogleAccount,
        encoded_group_email: &str,
    ) {
        let settings_url = self
            .inner
            .api_url(&format!("/groups/v1/groups/{}", encoded_group_email));
        let _ = self
            .inner
            .patch_json_generic_with_retry(
                acc,
                &settings_url,
                &[],
                &json!({ "allowExternalMembers": "true" }),
            )
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encode_path_segment_and_extract_next_page_token() {
        assert_eq!(
            encode_path_segment("team+sa@example.com"),
            "team%2Bsa%40example.com"
        );
        assert_eq!(
            extract_next_page_token(&json!({ "nextPageToken": "tok-123" })),
            "tok-123"
        );
        assert_eq!(extract_next_page_token(&json!({})), "");

        assert_eq!(
            validate_cloud_identity_resource_name("groups/01abc_def").unwrap(),
            "groups/01abc_def"
        );
        assert_eq!(
            validate_cloud_identity_resource_name("/groups/01abc/memberships/m-9").unwrap(),
            "groups/01abc/memberships/m-9"
        );
        assert!(validate_cloud_identity_resource_name("groups/../users/u1").is_err());
        assert!(validate_cloud_identity_resource_name("groups/01abc?foo=bar").is_err());
        assert!(validate_cloud_identity_resource_name("users/01abc").is_err());
        assert!(validate_cloud_identity_resource_name("groups/01abc/other/x").is_err());
    }

    #[test]
    fn test_parse_org_group_brief_variants() {
        assert!(parse_org_group_brief(&json!({})).is_none());
        assert!(parse_org_group_brief(&json!({ "email": "" })).is_none());

        let from_str = parse_org_group_brief(&json!({
            "email": "media@org.test",
            "name": "Media Pool",
            "directMembersCount": "42"
        }))
        .unwrap();
        assert_eq!(from_str.email, "media@org.test");
        assert_eq!(from_str.name, "Media Pool");
        assert_eq!(from_str.direct_members_count, Some(42));

        let from_num = parse_org_group_brief(&json!({
            "email": "fallback@org.test",
            "directMembersCount": 7
        }))
        .unwrap();
        assert_eq!(from_num.name, "fallback@org.test");
        assert_eq!(from_num.direct_members_count, Some(7));

        let invalid_count = parse_org_group_brief(&json!({
            "email": "bad@org.test",
            "directMembersCount": "not-a-num"
        }))
        .unwrap();
        assert_eq!(invalid_count.direct_members_count, None);
    }
}
