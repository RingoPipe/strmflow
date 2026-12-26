use crate::models::{DriveRecord, GoogleAccount};
use crate::sa_provision::SaProvisionService;
use anyhow::Result;
use std::collections::BTreeMap;

fn build_sorted_free_group_entries(
    by_email: BTreeMap<String, (Vec<String>, bool)>,
) -> Vec<serde_json::Value> {
    let mut out: Vec<serde_json::Value> = by_email
        .into_iter()
        .map(|(email, (drive_names, from_history))| {
            let manage_url = crate::gdrive::free_google_group_manage_url(&email);
            let source = if !drive_names.is_empty() {
                "drive_permissions"
            } else if from_history {
                "local_history"
            } else {
                "unknown"
            };
            serde_json::json!({
                "email": email,
                "drive_names": drive_names,
                "source": source,
                "manage_url": manage_url,
            })
        })
        .collect();
    // Sort drive-discovered groups first (most drives first), then alphabetically.
    out.sort_by(|a, b| {
        let la = a["drive_names"].as_array().map_or(0, Vec::len);
        let lb = b["drive_names"].as_array().map_or(0, Vec::len);
        lb.cmp(&la).then_with(|| {
            a["email"]
                .as_str()
                .unwrap_or("")
                .cmp(b["email"].as_str().unwrap_or(""))
        })
    });
    out
}

impl SaProvisionService {
    /// Saves a free `@googlegroups.com` email into local KV history (most-recent-first, max 30).
    pub async fn record_free_group_history(&self, email: &str) -> Result<()> {
        let norm = email.trim().to_ascii_lowercase();
        if !crate::gdrive::is_free_google_group_email(&norm) {
            return Ok(());
        }
        let mut items = self.list_free_group_history().await?;
        items.retain(|x| !x.eq_ignore_ascii_case(&norm));
        items.insert(0, norm);
        items.truncate(30);
        let raw = serde_json::to_string(&items)?;
        self.db.set_kv("free_group_history", &raw).await
    }

    pub async fn list_free_group_history(&self) -> Result<Vec<String>> {
        let Some(raw) = self.db.get_kv("free_group_history").await? else {
            return Ok(Vec::new());
        };
        let list: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
        Ok(list
            .into_iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| crate::gdrive::is_free_google_group_email(s))
            .collect())
    }

    async fn collect_free_groups_from_drive(
        &self,
        admin_acc: &GoogleAccount,
        drv: &DriveRecord,
        by_email: &mut BTreeMap<String, (Vec<String>, bool)>,
    ) {
        let perms = match self
            .gdrive
            .admin()
            .list_drive_permissions(admin_acc, &drv.drive_id)
            .await
        {
            Ok(perms) => perms,
            Err(err) => {
                tracing::debug!(
                    drive_id = %drv.drive_id,
                    error = %crate::sa_provision::helpers::sanitize_error_for_log(&err.to_string()),
                    "Skipping drive while reverse-discovering free Google Groups"
                );
                return;
            }
        };
        for p in perms {
            let em = p.email_address.trim().to_ascii_lowercase();
            if !p.perm_type.eq_ignore_ascii_case("group")
                || !crate::gdrive::is_free_google_group_email(&em)
            {
                continue;
            }
            let entry = by_email
                .entry(em.clone())
                .or_insert_with(|| (Vec::new(), false));
            if !entry.0.contains(&drv.drive_name) {
                entry.0.push(drv.drive_name.clone());
            }
            if let Err(err) = self.record_free_group_history(&em).await {
                tracing::warn!(
                    group_email = %em,
                    error = %err,
                    "Failed to record discovered free Google Group in local history"
                );
            }
        }
    }

    /// Discovers existing free `@googlegroups.com` groups by combining local KV history with
    /// optional Shared Drive `permissions.list` reverse-lookup (when `drive_admin_account_id` is provided).
    pub async fn list_free_groups_for_account(
        &self,
        drive_admin_account_id: Option<&str>,
    ) -> Result<Vec<serde_json::Value>> {
        let mut by_email: BTreeMap<String, (Vec<String>, bool)> = BTreeMap::new();
        for email in self.list_free_group_history().await? {
            by_email.entry(email).or_insert_with(|| (Vec::new(), true));
        }

        if let Some(admin_id) = drive_admin_account_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let admin_id_owned = admin_id.to_string();
            if let Some((admin_acc, drives)) = self
                .db
                .run_blocking(move |db| {
                    let Some(admin_acc) = db.get_account(&admin_id_owned)? else {
                        return Ok(None);
                    };
                    let drives = db.list_drives()?;
                    Ok(Some((admin_acc, drives)))
                })
                .await?
            {
                for drv in drives.into_iter().filter(|d| d.is_team_drive) {
                    self.collect_free_groups_from_drive(&admin_acc, &drv, &mut by_email)
                        .await;
                }
            }
        }

        Ok(build_sorted_free_group_entries(by_email))
    }
}

#[cfg(test)]
mod tests {
    use super::build_sorted_free_group_entries;
    use std::collections::BTreeMap;

    #[test]
    fn build_sorted_free_group_entries_orders_by_drive_count_then_email() {
        let mut map = BTreeMap::new();
        map.insert("z@googlegroups.com".to_string(), (vec![], true));
        map.insert(
            "b@googlegroups.com".to_string(),
            (vec!["D1".to_string()], false),
        );
        map.insert(
            "a@googlegroups.com".to_string(),
            (vec!["D1".to_string(), "D2".to_string()], true),
        );
        map.insert(
            "c@googlegroups.com".to_string(),
            (vec!["D3".to_string()], false),
        );

        let entries = build_sorted_free_group_entries(map);
        let emails: Vec<&str> = entries
            .iter()
            .map(|e| e["email"].as_str().unwrap())
            .collect();
        assert_eq!(
            emails,
            vec![
                "a@googlegroups.com",
                "b@googlegroups.com",
                "c@googlegroups.com",
                "z@googlegroups.com",
            ]
        );
        assert_eq!(entries[0]["source"], "drive_permissions");
        assert_eq!(entries[3]["source"], "local_history");
    }
}
