use crate::gdrive::abort::{AbortReason, RequestAbortCtx};
use crate::gdrive::auth::{AuthBackoffState, CachedSigningKey, CachedToken, GdriveAuthClient};
use crate::gdrive::drive::GdriveDriveClient;
use crate::gdrive::pool::PoolErrorKind;
use crate::gdrive::transport::TransportState;
use crate::outbound::OutboundPolicy;
use parking_lot::{Mutex, RwLock};
use reqwest::Client;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Default, Clone)]
pub(in crate::gdrive) struct AccountRuntimeState {
    pub(in crate::gdrive) inflight: usize,
    pub(in crate::gdrive) total_requests: u64,
    pub(in crate::gdrive) total_errors: u64,
    pub(in crate::gdrive) avg_latency_ms: f64,
    pub(in crate::gdrive) consecutive_failures: u32,
    pub(in crate::gdrive) cooldown_until: Option<Instant>,
    pub(in crate::gdrive) dead_reason: Option<String>,
    pub(in crate::gdrive) read_denied_drives: HashMap<String, Instant>,
    pub(in crate::gdrive) write_denied_drives: HashMap<String, Instant>,
}

#[derive(Default)]
pub(in crate::gdrive) struct PoolState {
    pub(in crate::gdrive) health: HashMap<String, AccountRuntimeState>,
    pub(in crate::gdrive) rr_cursors: HashMap<String, usize>,
}

#[cfg(test)]
#[derive(Default)]
pub(in crate::gdrive) struct TestOverrides {
    pub(in crate::gdrive) drive_api_base: Option<String>,
    pub(in crate::gdrive) token_uri_override: Option<String>,
    pub(in crate::gdrive) iam_api_base: Option<String>,
    pub(in crate::gdrive) admin_api_base: Option<String>,
    pub(in crate::gdrive) cloud_identity_api_base: Option<String>,
    pub(in crate::gdrive) cloud_resource_manager_api_base: Option<String>,
    pub(in crate::gdrive) service_usage_api_base: Option<String>,
    pub(in crate::gdrive) rate_limit_cooldown_override: Option<Duration>,
}

pub type PoolErrorHook = Arc<dyn Fn(String, String, PoolErrorKind, String) + Send + Sync>;

pub(in crate::gdrive) struct HubInner {
    // Immutable base URLs (zero locks on hot path)
    pub(super) api_base_url: String,
    pub(super) oauth_base_url: String,
    // Transport subsystem
    pub(in crate::gdrive) outbound_policy: Arc<RwLock<OutboundPolicy>>,
    pub(in crate::gdrive) transport: RwLock<TransportState>,
    pub(in crate::gdrive) qps_limit: AtomicU64,
    pub(in crate::gdrive) list_delay_ms: AtomicU64,
    pub(in crate::gdrive) calibration_interval: RwLock<Duration>,
    pub(in crate::gdrive) drive_denial_ttl: RwLock<Duration>,
    pub(in crate::gdrive) retry_backoff_override_ms: RwLock<Option<u64>>,
    pub(in crate::gdrive) retry_after_cap: RwLock<Duration>,
    pub(in crate::gdrive) max_pool_cooldown_wait: RwLock<Duration>,
    pub(in crate::gdrive) reconfigure_lock: Mutex<()>,
    // Auth subsystem
    pub(in crate::gdrive) tokens: RwLock<HashMap<String, CachedToken>>,
    pub(in crate::gdrive) token_generation: AtomicU64,
    pub(in crate::gdrive) auth_backoffs: RwLock<HashMap<String, AuthBackoffState>>,
    pub(in crate::gdrive) sa_signing_keys: RwLock<HashMap<String, CachedSigningKey>>,
    pub(in crate::gdrive) token_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    // Rate pacing subsystem
    pub(in crate::gdrive) account_slots: Mutex<HashMap<String, Arc<tokio::sync::Mutex<Instant>>>>,
    // Pool scheduling and health subsystem
    pub(in crate::gdrive) pool: Arc<Mutex<PoolState>>,
    pub(in crate::gdrive) pool_error_hook: RwLock<Option<PoolErrorHook>>,
    pub(in crate::gdrive) clock_offset_ns: Arc<AtomicU64>,
    #[cfg(test)]
    pub(in crate::gdrive) test_overrides: RwLock<TestOverrides>,
}

pub(in crate::gdrive) fn clock_now(clock_offset_ns: &AtomicU64) -> Instant {
    let offset_ns = clock_offset_ns.load(Ordering::Acquire);
    let base = Instant::now();
    if offset_ns == 0 {
        base
    } else {
        base.checked_add(Duration::from_nanos(offset_ns))
            .unwrap_or(base)
    }
}

impl HubInner {
    pub(in crate::gdrive) fn auth(&self) -> GdriveAuthClient<'_> {
        GdriveAuthClient { inner: self }
    }

    pub(in crate::gdrive) fn drive(&self) -> GdriveDriveClient<'_> {
        GdriveDriveClient { inner: self }
    }

    pub(in crate::gdrive) fn get_client(&self) -> Client {
        self.transport.read().client.clone()
    }

    pub(in crate::gdrive) fn get_transfer_client(&self) -> Client {
        self.transport.read().transfer_client.clone()
    }

    pub(in crate::gdrive) fn list_delay_ms(&self) -> u64 {
        self.list_delay_ms.load(Ordering::Acquire)
    }

    pub(in crate::gdrive) async fn sleep_list_delay(
        &self,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Option<AbortReason> {
        let delay_ms = self.list_delay_ms();
        if delay_ms == 0 {
            return abort_ctx.and_then(|ctx| ctx.check_aborted());
        }
        let dur = Duration::from_millis(delay_ms);
        if let Some(ctx) = abort_ctx {
            ctx.sleep_interruptible(dur).await
        } else {
            tokio::time::sleep(dur).await;
            None
        }
    }

    pub(in crate::gdrive) fn retry_after_cap(&self) -> Duration {
        *self.retry_after_cap.read()
    }

    pub(in crate::gdrive) fn max_pool_cooldown_wait(&self) -> Duration {
        *self.max_pool_cooldown_wait.read()
    }

    pub(in crate::gdrive) fn now(&self) -> Instant {
        clock_now(&self.clock_offset_ns)
    }

    pub(in crate::gdrive) fn reset_all_account_slots(&self) {
        let mut slots = self.account_slots.lock();
        let now = self.now();
        for pacer in slots.values() {
            if let Ok(mut next_slot) = pacer.try_lock() {
                if *next_slot > now {
                    *next_slot = now;
                }
            }
        }
        slots.clear();
    }

    pub(in crate::gdrive) fn reset_account_slots(&self, account_ids: &[&str]) {
        let mut slots = self.account_slots.lock();
        let now = self.now();
        for id in account_ids {
            if let Some(pacer) = slots.remove(*id) {
                if let Ok(mut next_slot) = pacer.try_lock() {
                    if *next_slot > now {
                        *next_slot = now;
                    }
                }
            }
        }
    }

    #[cfg(test)]
    pub(in crate::gdrive) fn test_rate_limit_cooldown(&self) -> Option<Duration> {
        self.test_overrides.read().rate_limit_cooldown_override
    }
}
