use crate::integrations::IntegrationDispatcher;
use std::sync::Arc;
use std::time::{Duration, Instant};

const WECHAT_TOKEN_REFRESH_MARGIN_SECS: u64 = 300;
const WECHAT_TOKEN_MAX_EXPIRES_IN_SECS: u64 = 86_400;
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
    let bounded_expires = expires_in_secs.min(WECHAT_TOKEN_MAX_EXPIRES_IN_SECS);
    let effective_ttl = bounded_expires.saturating_sub(WECHAT_TOKEN_REFRESH_MARGIN_SECS);
    if effective_ttl == 0 {
        dispatcher.wechat_token_cache.write().remove(&key);
        return;
    }

    let now = Instant::now();
    let Some(expires_at) = now.checked_add(Duration::from_secs(effective_ttl)) else {
        dispatcher.wechat_token_cache.write().remove(&key);
        return;
    };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_redacts_wechat_secrets() {
        let key = WeChatTokenKey {
            proxy: "https://qyapi.weixin.qq.com".into(),
            corpid: "ww123".into(),
            appsecret: "super-secret-value".into(),
        };
        let key_dbg = format!("{:?}", key);
        assert!(key_dbg.contains("[REDACTED]"));
        assert!(!key_dbg.contains("super-secret-value"));

        let cached = CachedWeChatToken {
            access_token: "live-access-token-xyz".into(),
            expires_at: Instant::now() + Duration::from_secs(600),
        };
        let cached_dbg = format!("{:?}", cached);
        assert!(cached_dbg.contains("[REDACTED]"));
        assert!(!cached_dbg.contains("live-access-token-xyz"));
    }

    #[test]
    fn cache_skips_short_ttl_and_filters_failed_tokens() {
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let key = WeChatTokenKey {
            proxy: "https://qyapi.weixin.qq.com".into(),
            corpid: "corp-a".into(),
            appsecret: "sec-a".into(),
        };

        // TTL at or below the 300s safety margin must not be cached.
        store_cached_wechat_token(&dispatcher, key.clone(), "short-tok", 300);
        assert!(read_cached_wechat_token(&dispatcher, &key, None).is_none());

        store_cached_wechat_token(&dispatcher, key.clone(), "good-tok", 7200);
        assert_eq!(
            read_cached_wechat_token(&dispatcher, &key, None).as_deref(),
            Some("good-tok")
        );
        assert_eq!(
            read_cached_wechat_token(&dispatcher, &key, Some("other-tok")).as_deref(),
            Some("good-tok")
        );
        assert!(read_cached_wechat_token(&dispatcher, &key, Some("good-tok")).is_none());

        // Invalidation only removes the entry when failed_token matches.
        invalidate_wechat_token(
            &dispatcher,
            &key.proxy,
            &key.corpid,
            &key.appsecret,
            "wrong",
        );
        assert_eq!(
            read_cached_wechat_token(&dispatcher, &key, None).as_deref(),
            Some("good-tok")
        );
        invalidate_wechat_token(
            &dispatcher,
            &key.proxy,
            &key.corpid,
            &key.appsecret,
            "good-tok",
        );
        assert!(read_cached_wechat_token(&dispatcher, &key, None).is_none());
    }

    #[test]
    fn cache_clamps_extreme_ttl_without_overflow_and_evicts_stale_on_short_ttl() {
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let key = WeChatTokenKey {
            proxy: "https://qyapi.weixin.qq.com".into(),
            corpid: "corp-overflow".into(),
            appsecret: "sec-overflow".into(),
        };

        // Extreme expires_in must clamp cleanly instead of panicking on Instant arithmetic.
        store_cached_wechat_token(&dispatcher, key.clone(), "clamped-tok", u64::MAX);
        assert_eq!(
            read_cached_wechat_token(&dispatcher, &key, None).as_deref(),
            Some("clamped-tok")
        );

        // A refreshed token with TTL at or below the 300s margin must evict any prior entry.
        store_cached_wechat_token(&dispatcher, key.clone(), "short-refresh", 120);
        assert!(read_cached_wechat_token(&dispatcher, &key, None).is_none());
    }
}
