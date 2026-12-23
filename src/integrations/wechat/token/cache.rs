use crate::integrations::IntegrationDispatcher;
use std::sync::Arc;
use std::time::{Duration, Instant};

const WECHAT_TOKEN_REFRESH_MARGIN_SECS: u64 = 300;
pub(in crate::integrations) const WECHAT_TOKEN_CACHE_MAX_ENTRIES: usize = 64;

#[derive(Clone, PartialEq, Eq, Hash)]
pub(in crate::integrations) struct WeChatTokenKey {
    pub(in crate::integrations) proxy: String,
    pub(in crate::integrations) corpid: String,
    pub(in crate::integrations) appsecret: String,
}

impl std::fmt::Debug for WeChatTokenKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WeChatTokenKey")
            .field("proxy", &self.proxy)
            .field("corpid", &self.corpid)
            .field("appsecret", &"[REDACTED]")
            .finish()
    }
}

#[derive(Clone)]
pub(in crate::integrations) struct CachedWeChatToken {
    pub(in crate::integrations) access_token: String,
    pub(in crate::integrations) expires_at: Instant,
}

impl std::fmt::Debug for CachedWeChatToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedWeChatToken")
            .field("access_token", &"[REDACTED]")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

pub(super) fn get_wechat_token_lock(
    dispatcher: &IntegrationDispatcher,
    key: &WeChatTokenKey,
) -> Arc<tokio::sync::Mutex<()>> {
    let mut locks = dispatcher.wechat_token_locks.lock();
    if locks.len() >= WECHAT_TOKEN_CACHE_MAX_ENTRIES {
        locks.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    Arc::clone(
        locks
            .entry(key.clone())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
    )
}

pub(super) fn read_cached_wechat_token(
    dispatcher: &IntegrationDispatcher,
    key: &WeChatTokenKey,
    failed_token: Option<&str>,
) -> Option<String> {
    let now = Instant::now();
    let guard = dispatcher.wechat_token_cache.read();
    guard.get(key).and_then(|entry| {
        if now < entry.expires_at && failed_token.is_none_or(|failed| entry.access_token != failed)
        {
            Some(entry.access_token.clone())
        } else {
            None
        }
    })
}

pub(super) fn store_cached_wechat_token(
    dispatcher: &IntegrationDispatcher,
    key: WeChatTokenKey,
    access_token: &str,
    expires_in_secs: u64,
) {
    let effective_ttl = expires_in_secs.saturating_sub(WECHAT_TOKEN_REFRESH_MARGIN_SECS);
    if effective_ttl == 0 {
        return;
    }

    let now = Instant::now();
    let expires_at = now + Duration::from_secs(effective_ttl);
    let mut guard = dispatcher.wechat_token_cache.write();
    guard.retain(|_, entry| now < entry.expires_at);
    while !guard.contains_key(&key) && guard.len() >= WECHAT_TOKEN_CACHE_MAX_ENTRIES {
        let Some(oldest_key) = guard
            .iter()
            .min_by_key(|(_, entry)| entry.expires_at)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        guard.remove(&oldest_key);
    }
    guard.insert(
        key,
        CachedWeChatToken {
            access_token: access_token.to_string(),
            expires_at,
        },
    );
}

pub(in crate::integrations) fn invalidate_wechat_token(
    dispatcher: &IntegrationDispatcher,
    proxy: &str,
    corpid: &str,
    appsecret: &str,
    failed_token: &str,
) {
    let key = WeChatTokenKey {
        proxy: proxy.to_string(),
        corpid: corpid.to_string(),
        appsecret: appsecret.to_string(),
    };
    let mut guard = dispatcher.wechat_token_cache.write();
    if guard
        .get(&key)
        .is_some_and(|entry| entry.access_token == failed_token)
    {
        guard.remove(&key);
    }
}
