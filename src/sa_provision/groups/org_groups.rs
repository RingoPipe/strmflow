use crate::models::OrgGroupBrief;
use crate::sa_provision::helpers::sanitize_error_for_log;
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};

fn extract_custom_org_domain(email: &str) -> String {
    email
        .trim()
        .split_once('@')
        .map(|(_, d)| d.trim().to_ascii_lowercase())
        .filter(|d| {
            !d.is_empty()
                && d.contains('.')
                && !d.starts_with('.')
                && !d.ends_with('.')
                && !d.contains("..")
                && !d.chars().any(char::is_whitespace)
                && !d.bytes().any(|b| b.is_ascii_control())
                && d != "gmail.com"
                && d != "googlemail.com"
        })
        .unwrap_or_default()
}

impl SaProvisionService {
    /// Lists Cloud Identity / Google Workspace groups under the admin account's custom domain.
    pub async fn list_org_groups_for_account(
        &self,
        account_id: &str,
    ) -> Result<Vec<OrgGroupBrief>> {
        let acc = self
            .db
            .get_account(account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("请选择域名群组管理员账号"))?;
        if acc.is_service_account() {
            bail!("域名群组管理员账号必须是人类 OAuth 账号");
        }
        let domain = extract_custom_org_domain(&acc.email);
        self.gdrive
            .admin()
            .org_list_groups(&acc, &domain)
            .await
            .map_err(|e| anyhow!("{}", sanitize_error_for_log(&format!("{:#}", e))))
    }
}

#[cfg(test)]
mod tests {
    use super::extract_custom_org_domain;

    #[test]
    fn extract_custom_org_domain_filters_consumer_and_invalid_addresses() {
        assert_eq!(
            extract_custom_org_domain("admin@Example.COM "),
            "example.com"
        );
        assert_eq!(extract_custom_org_domain("user@gmail.com"), "");
        assert_eq!(extract_custom_org_domain("user@GoogleMail.com"), "");
        assert_eq!(extract_custom_org_domain("no-at-sign"), "");
        assert_eq!(extract_custom_org_domain("user@"), "");
    }
}
