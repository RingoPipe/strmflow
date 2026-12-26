use super::EmbyClient;
use crate::integrations::http::{
    join_url, normalize_base_url, validate_target_url, IntegrationTarget,
};
use crate::integrations::IntegrationDispatcher;
use crate::models::{EmbyServerConfig, MediaServerType};
use anyhow::Result;
use std::borrow::Cow;
use std::time::Duration;

impl<'a> EmbyClient<'a> {
    pub(in crate::integrations) fn from_server(
        dispatcher: &'a IntegrationDispatcher,
        srv: &'a EmbyServerConfig,
    ) -> Self {
        Self {
            dispatcher,
            server_id: srv.id.trim(),
            server_type: srv.server_type,
            base: normalize_base_url(&srv.host),
            api_key: srv.api_key.trim(),
        }
    }

    pub(in crate::integrations) fn base(&self) -> &'a str {
        self.base
    }

    pub(in crate::integrations) fn is_jellyfin(&self) -> bool {
        self.server_type == MediaServerType::Jellyfin
    }

    pub(in crate::integrations::emby) fn redact_secret(&self, raw: &str) -> String {
        if self.api_key.is_empty() {
            raw.to_string()
        } else {
            raw.replace(self.api_key, "***")
        }
    }

    pub(in crate::integrations) fn normalize_path<'p>(&self, path: &'p str) -> Cow<'p, str> {
        match self.server_type {
            MediaServerType::Emby => Cow::Borrowed(path),
            MediaServerType::Jellyfin => {
                if let Some(rest) = path.strip_prefix("/emby/") {
                    Cow::Owned(format!("/{}", rest))
                } else if path == "/emby" {
                    Cow::Borrowed("/")
                } else {
                    Cow::Borrowed(path)
                }
            }
        }
    }

    pub(in crate::integrations) fn validated_url(&self, path: &str) -> Result<String> {
        let normalized = self.normalize_path(path);
        let url = join_url(self.base, normalized.as_ref());
        validate_target_url(self.dispatcher, IntegrationTarget::Emby, &url)?;
        Ok(url)
    }

    pub(super) fn build_request(
        &self,
        method: reqwest::Method,
        path: &str,
        extra_query: &[(&str, &str)],
        timeout: Option<Duration>,
    ) -> Result<reqwest::RequestBuilder> {
        let url = self.validated_url(path)?;
        let mut req = self
            .dispatcher
            .lan_client
            .request(method, &url)
            .header("X-Emby-Token", self.api_key);
        if self.server_type == MediaServerType::Emby {
            req = req.query(&[("api_key", self.api_key)]);
        }
        if !extra_query.is_empty() {
            req = req.query(extra_query);
        }
        if let Some(t) = timeout {
            req = req.timeout(t);
        }
        Ok(req)
    }
}
