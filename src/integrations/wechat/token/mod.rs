mod cache;
mod fetch;
mod parse;

#[cfg(test)]
pub(in crate::integrations) use cache::WECHAT_TOKEN_CACHE_MAX_ENTRIES;
pub(in crate::integrations) use cache::{
    invalidate_wechat_token, CachedWeChatToken, WeChatTokenKey,
};
pub(super) use parse::{
    is_wechat_rate_limit_errcode, is_wechat_token_expired_errcode, redact_wechat_secret,
};

use crate::integrations::http::{
    join_url, validate_target_url, CancelSignal, IntegrationTarget, RetryPolicy,
};
use crate::integrations::IntegrationDispatcher;
use anyhow::{bail, Result};

pub(super) async fn get_wechat_access_token(
    dispatcher: &IntegrationDispatcher,
    proxy: &str,
    corpid: &str,
    appsecret: &str,
    failed_token: Option<&str>,
    policy: RetryPolicy,
    cancel: &mut CancelSignal<'_>,
) -> Result<String> {
    if cancel.is_cancelled() {
        bail!("企微推送已取消");
    }
    let key = WeChatTokenKey {
        proxy: proxy.to_string(),
        corpid: corpid.to_string(),
        appsecret: appsecret.to_string(),
    };
    let tok_url = join_url(proxy, "/cgi-bin/gettoken");
    validate_target_url(dispatcher, IntegrationTarget::Wechat, &tok_url)?;

    if let Some(token) = cache::read_cached_wechat_token(dispatcher, &key, failed_token) {
        return Ok(token);
    }
    let key_lock = cache::get_wechat_token_lock(dispatcher, &key);
    let _flight_guard = tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("企微推送已取消"),
        guard = key_lock.lock() => guard,
    };
    if let Some(token) = cache::read_cached_wechat_token(dispatcher, &key, failed_token) {
        return Ok(token);
    }

    let fetched =
        fetch::fetch_wechat_access_token(dispatcher, &tok_url, corpid, appsecret, policy, cancel)
            .await?;

    cache::store_cached_wechat_token(
        dispatcher,
        key,
        &fetched.access_token,
        fetched.expires_in_secs,
    );

    Ok(fetched.access_token)
}
