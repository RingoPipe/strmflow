use super::super::GdriveAdminClient;
use crate::models::{GoogleAccount, OrgGroupBrief};
use anyhow::Result;
use serde_json::{json, Value};

pub(super) fn encode_path_segment(raw: &str) -> String {
    url::form_urlencoded::byte_serialize(raw.as_bytes()).collect()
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
