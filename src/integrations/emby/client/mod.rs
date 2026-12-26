mod http;
mod request;
mod server_test;

use crate::integrations::IntegrationDispatcher;
use crate::models::MediaServerType;
use std::time::Duration;

pub(in crate::integrations) const MAX_CONCURRENT_EMBY_SERVERS: usize = 8;
pub(super) const EMBY_POST_TIMEOUT: Duration = Duration::from_secs(20);
pub(super) const EMBY_ITEMS_QUERY_TIMEOUT: Duration = Duration::from_secs(20);
pub(super) const EMBY_SYNC_MEDIA_INFO_TIMEOUT: Duration = Duration::from_secs(30);

pub(in crate::integrations) struct EmbyClient<'a> {
    pub(super) dispatcher: &'a IntegrationDispatcher,
    pub(super) server_id: &'a str,
    pub(super) server_type: MediaServerType,
    pub(super) base: &'a str,
    pub(super) api_key: &'a str,
}

pub(in crate::integrations) use server_test::test_emby_server;
pub use server_test::EmbyTestResult;
