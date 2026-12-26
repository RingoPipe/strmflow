use super::{GoogleDriveHub, PoolErrorHook};
use crate::gdrive::admin::GdriveAdminClient;
use crate::gdrive::auth::GdriveAuthClient;
use crate::gdrive::drive::GdriveDriveClient;
use crate::gdrive::pool::GdrivePoolClient;
use crate::gdrive::tree::GdriveTreeClient;
use reqwest::Client;
use std::sync::atomic::Ordering;
use std::time::Duration;

impl GoogleDriveHub {
    /// Returns a zero-cost borrowed client for GCP IAM, Org Group, and Shared Drive admin APIs.
    pub fn admin(&self) -> GdriveAdminClient<'_> {
        GdriveAdminClient { inner: &self.inner }
    }

    /// Returns a zero-cost borrowed client for OAuth2 / Service Account authentication APIs.
    pub fn auth(&self) -> GdriveAuthClient<'_> {
        GdriveAuthClient { inner: &self.inner }
    }

    /// Returns a zero-cost borrowed client for single-account Google Drive APIs.
    pub fn drive(&self) -> GdriveDriveClient<'_> {
        GdriveDriveClient { inner: &self.inner }
    }

    /// Returns a zero-cost borrowed client for multi-account pool scheduling and pooled Drive APIs.
    pub fn pool(&self) -> GdrivePoolClient<'_> {
        GdrivePoolClient { inner: &self.inner }
    }

    /// Returns a zero-cost borrowed client for full-drive and sharded tree pull APIs.
    pub fn tree(&self) -> GdriveTreeClient<'_> {
        GdriveTreeClient { hub: self }
    }

    pub fn list_delay_ms(&self) -> u64 {
        self.inner.list_delay_ms()
    }

    pub fn set_list_delay_ms(&self, delay_ms: u64) {
        self.inner
            .list_delay_ms
            .store(delay_ms.min(60_000), Ordering::Release);
    }

    pub fn invalidate_account_cache(&self, account_id: &str) {
        self.inner.tokens.write().remove(account_id);
        self.inner.auth_backoffs.write().remove(account_id);
        self.inner.sa_signing_keys.write().remove(account_id);
        self.inner.reset_account_slots(&[account_id]);
        let mut pool = self.inner.pool.lock();
        if let Some(st) = pool.health.get_mut(account_id) {
            st.cooldown_until = None;
            st.dead_reason = None;
            st.consecutive_failures = 0;
            st.read_denied_drives.clear();
            st.write_denied_drives.clear();
        }
    }

    pub fn reset_accounts_health(&self, account_ids: &[String]) {
        {
            let mut tokens = self.inner.tokens.write();
            for id in account_ids {
                tokens.remove(id);
            }
        }
        {
            let mut backoffs = self.inner.auth_backoffs.write();
            for id in account_ids {
                backoffs.remove(id);
            }
        }
        {
            let mut keys = self.inner.sa_signing_keys.write();
            for id in account_ids {
                keys.remove(id);
            }
        }
        {
            let id_refs: Vec<&str> = account_ids.iter().map(String::as_str).collect();
            self.inner.reset_account_slots(&id_refs);
        }
        {
            let mut pool = self.inner.pool.lock();
            for id in account_ids {
                if let Some(st) = pool.health.get_mut(id) {
                    st.cooldown_until = None;
                    st.dead_reason = None;
                    st.consecutive_failures = 0;
                    st.read_denied_drives.clear();
                    st.write_denied_drives.clear();
                }
            }
        }
    }

    pub fn get_client(&self) -> Client {
        self.inner.get_client()
    }

    pub fn set_pool_error_hook(&self, hook: Option<PoolErrorHook>) {
        *self.inner.pool_error_hook.write() = hook;
    }

    #[doc(hidden)]
    pub fn advance_clock(&self, delta: Duration) {
        let add_ns = u64::try_from(delta.as_nanos()).unwrap_or(u64::MAX);
        let _ = self
            .inner
            .clock_offset_ns
            .try_update(Ordering::AcqRel, Ordering::Acquire, |cur| {
                Some(cur.saturating_add(add_ns))
            });
    }

    #[doc(hidden)]
    pub fn set_retry_backoff_ms(&self, ms: u64) {
        *self.inner.retry_backoff_override_ms.write() = Some(ms.min(60_000));
    }
}
