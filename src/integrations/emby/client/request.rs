use super::EmbyClient;
use crate::integrations::http::{
    join_url, normalize_base_url, validate_target_url, IntegrationTarget,
};
use crate::integrations::IntegrationDispatcher;
use crate::models::EmbyServerConfig;
use anyhow::Result;
use std::time::Duration;

impl<'a> EmbyClient<'a> {
    pub(in crate::integrations) fn from_server(
        dispatcher: &'a IntegrationDispatcher,
        srv: &'a EmbyServerConfig,
    ) -> Self {
        Self {
            dispatcher,
            server_id: srv.id.trim(),
            base: normalize_base_url(&srv.host),
            api_key: srv.api_key.trim(),
        }
    }

    pub(in crate::integrations) fn base(&self) -> &'a str {
        self.base
    }

    pub(in crate::integrations) fn validated_url(&self, path: &str) -> Result<String> {
        let url = join_url(self.base, path);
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
            .query(&[("api_key", self.api_key)]);
        if !extra_query.is_empty() {
            req = req.query(extra_query);
        }
        if let Some(t) = timeout {
            req = req.timeout(t);
        }
        Ok(req)
    }
}
