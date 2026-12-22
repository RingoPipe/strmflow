use super::policy::OutboundPolicy;
use parking_lot::RwLock;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;

/// Maximum number of HTTP redirects followed for outbound requests.
pub const MAX_REDIRECT_HOPS: usize = 5;

type AsyncLookupFn = Arc<
    dyn Fn(String) -> Pin<Box<dyn Future<Output = std::io::Result<Vec<SocketAddr>>> + Send>>
        + Send
        + Sync,
>;

/// Custom `reqwest::dns::Resolve` implementation that validates every resolved IP
/// against the live `OutboundPolicy` at socket connection time, preventing DNS rebinding.
#[derive(Clone)]
pub struct ValidatingDnsResolver {
    policy: Arc<RwLock<OutboundPolicy>>,
    lookup: AsyncLookupFn,
}

impl ValidatingDnsResolver {
    pub fn new(policy: Arc<RwLock<OutboundPolicy>>) -> Self {
        let lookup: AsyncLookupFn = Arc::new(|host: String| {
            Box::pin(async move {
                let addrs = tokio::net::lookup_host((host.as_str(), 0)).await?;
                Ok(addrs.collect())
            })
        });
        Self { policy, lookup }
    }

    #[cfg(test)]
    pub fn with_lookup<F, Fut>(policy: Arc<RwLock<OutboundPolicy>>, lookup: F) -> Self
    where
        F: Fn(String) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = std::io::Result<Vec<SocketAddr>>> + Send + 'static,
    {
        let lookup: AsyncLookupFn = Arc::new(move |host: String| Box::pin(lookup(host)));
        Self { policy, lookup }
    }
}

impl Resolve for ValidatingDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let policy = self.policy.clone();
        let lookup = self.lookup.clone();
        Box::pin(async move {
            let host = name.as_str().to_string();
            let addrs = (lookup)(host.clone())
                .await
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?;

            if addrs.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::AddrNotAvailable,
                    format!("DNS 解析未返回 '{}' 的有效地址", host),
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }

            let guard = policy.read();
            for addr in &addrs {
                guard.check_ip(addr.ip(), Some(&host)).map_err(|e| {
                    Box::new(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        e.to_string(),
                    )) as Box<dyn std::error::Error + Send + Sync>
                })?;
            }

            let iter: Addrs = Box::new(addrs.into_iter());
            Ok(iter)
        })
    }
}

/// Builds a `reqwest` redirect policy that validates every redirect hop against
/// the live `OutboundPolicy` and caps the redirect chain at `MAX_REDIRECT_HOPS`.
pub fn build_redirect_policy(policy: Arc<RwLock<OutboundPolicy>>) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= MAX_REDIRECT_HOPS {
            return attempt.error(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!(
                    "出站请求已拦截：重定向次数超过上限（{} 次）",
                    MAX_REDIRECT_HOPS
                ),
            ));
        }
        let next_url = attempt.url().as_str();
        if let Err(err) = policy.read().validate_url(next_url) {
            return attempt.error(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                err.to_string(),
            ));
        }
        attempt.follow()
    })
}

/// Truncates an upstream response body for server-side diagnostic logging only.
pub fn truncate_body_for_log(body: &str, max_chars: usize) -> String {
    let cleaned: String = body
        .chars()
        .take(max_chars)
        .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
        .collect();
    if body.chars().count() > max_chars {
        format!("{}...(truncated)", cleaned)
    } else {
        cleaned
    }
}
