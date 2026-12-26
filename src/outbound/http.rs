use super::ip::{is_blocked_metadata_hostname, normalize_hostname};
use super::policy::OutboundPolicy;
use parking_lot::RwLock;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

/// Maximum number of HTTP redirects followed for outbound requests.
pub const MAX_REDIRECT_HOPS: usize = 5;

/// Upper bound for system DNS resolution in `ValidatingDnsResolver::new`.
const DNS_LOOKUP_TIMEOUT: Duration = Duration::from_secs(10);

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
                let addrs = tokio::time::timeout(
                    DNS_LOOKUP_TIMEOUT,
                    tokio::net::lookup_host((host.as_str(), 0)),
                )
                .await
                .map_err(|_| {
                    std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        format!("DNS 解析 '{}' 超时", host),
                    )
                })??;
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
            let norm_host = normalize_hostname(&host);
            if is_blocked_metadata_hostname(&norm_host) {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!(
                        "出站请求已拦截：目标主机 '{}' 是禁止访问的云元数据端点",
                        norm_host
                    ),
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }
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
    let mut chars = body.chars();
    let mut cleaned: String = chars
        .by_ref()
        .take(max_chars)
        .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
        .collect();
    if chars.next().is_some() {
        cleaned.push_str("...(truncated)");
    }
    cleaned
}

fn normalized_http_origin(raw: &str) -> Option<(String, String, u16)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    let scheme = parsed.scheme();
    if !matches!(scheme, "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?.trim();
    if host.is_empty() {
        return None;
    }
    let port = parsed
        .port()
        .unwrap_or(if scheme == "https" { 443 } else { 80 });
    Some((scheme.to_string(), host.to_ascii_lowercase(), port))
}

/// Returns true iff both URLs are valid `http`/`https` URLs sharing the exact same
/// `(scheme, lowercase host, effective port)` origin.
pub fn http_origin_matches(incoming: &str, existing: &str) -> bool {
    match (
        normalized_http_origin(incoming),
        normalized_http_origin(existing),
    ) {
        (Some(inc), Some(ext)) => inc == ext,
        _ => false,
    }
}
