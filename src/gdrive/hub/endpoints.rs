use super::HubInner;

impl HubInner {
    pub(in crate::gdrive) fn api_url(&self, path: &str) -> String {
        let base = &self.api_base_url;
        if path.starts_with('/') {
            format!("{}{}", base, path)
        } else {
            format!("{}/{}", base, path)
        }
    }

    pub(in crate::gdrive) fn oauth_url(&self, path: &str) -> String {
        let base = &self.oauth_base_url;
        if path.starts_with('/') {
            format!("{}{}", base, path)
        } else {
            format!("{}/{}", base, path)
        }
    }

    pub(in crate::gdrive) fn drive_v3_url(&self, path: &str) -> String {
        #[cfg(test)]
        if let Some(base) = self.test_overrides.read().drive_api_base.as_deref() {
            return format!("{}{}", base.trim_end_matches('/'), path);
        }
        self.api_url(&format!("/drive/v3{}", path))
    }

    pub(in crate::gdrive) fn iam_v1_url(&self, path: &str) -> String {
        #[cfg(test)]
        if let Some(base) = self.test_overrides.read().iam_api_base.as_deref() {
            return format!("{}/v1{}", base.trim_end_matches('/'), path);
        }
        format!("https://iam.googleapis.com/v1{}", path)
    }

    pub(in crate::gdrive) fn admin_directory_v1_url(&self, path: &str) -> String {
        #[cfg(test)]
        if let Some(base) = self.test_overrides.read().admin_api_base.as_deref() {
            return format!("{}/admin/directory/v1{}", base.trim_end_matches('/'), path);
        }
        format!("https://admin.googleapis.com/admin/directory/v1{}", path)
    }

    pub(in crate::gdrive) fn cloud_identity_v1_url(&self, path: &str) -> String {
        #[cfg(test)]
        if let Some(base) = self
            .test_overrides
            .read()
            .cloud_identity_api_base
            .as_deref()
        {
            return format!("{}/v1{}", base.trim_end_matches('/'), path);
        }
        format!("https://cloudidentity.googleapis.com/v1{}", path)
    }

    pub(in crate::gdrive) fn cloud_resource_manager_v1_url(&self, path: &str) -> String {
        #[cfg(test)]
        if let Some(base) = self
            .test_overrides
            .read()
            .cloud_resource_manager_api_base
            .as_deref()
        {
            return format!("{}/v1{}", base.trim_end_matches('/'), path);
        }
        format!("https://cloudresourcemanager.googleapis.com/v1{}", path)
    }

    pub(in crate::gdrive) fn service_usage_v1_url(&self, path: &str) -> String {
        #[cfg(test)]
        if let Some(base) = self.test_overrides.read().service_usage_api_base.as_deref() {
            return format!("{}/v1{}", base.trim_end_matches('/'), path);
        }
        format!("https://serviceusage.googleapis.com/v1{}", path)
    }
}
