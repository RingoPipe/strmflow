use super::allowlist::parse_bool_str;
use super::*;
use parking_lot::RwLock;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;

#[test]
fn rejects_disallowed_schemes_credentials_and_malformed_urls() {
    let policy = OutboundPolicy::default();

    for bad in [
        "",
        "   ",
        "not-a-url",
        "file:///etc/passwd",
        "ftp://example.com/file",
        "gopher://127.0.0.1:6379/_INFO",
        "javascript:alert(1)",
        "http://user:pass@example.com/hook",
        "https://admin@example.com/hook",
        "http://:secret@example.com/hook",
        "http:///no-host",
        "http://example.com\n/injected",
    ] {
        assert!(
            policy.validate_url(bad).is_err(),
            "expected URL to be rejected: {}",
            bad
        );
    }

    assert!(policy
        .validate_url("https://api.example.com/webhook")
        .is_ok());
    assert!(policy
        .validate_url("http://93.184.216.34:8080/hook")
        .is_ok());
}

#[test]
fn default_self_hosted_policy_allows_lan_docker_loopback_and_unconditionally_blocks_metadata() {
    let policy = OutboundPolicy::default();

    // Unconditionally blocked even in default self-hosted mode
    let unconditionally_blocked = [
        // Cloud metadata hostnames
        "http://metadata.google.internal/computeMetadata/v1/",
        "http://metadata.goog/computeMetadata/v1/",
        "http://METADATA.GOOGLE.INTERNAL./computeMetadata/v1/",
        // IPv4 link-local & cloud metadata
        "http://169.254.169.254/latest/meta-data/",
        "http://169.254.0.1/",
        // IPv6 link-local & AWS IPv6 IMDSv2
        "http://[fe80::1]/",
        "http://[fd00:ec2::254]/latest/meta-data/",
        // IPv4 & IPv6 unspecified
        "http://0.0.0.0:8080/",
        "http://0.1.2.3/",
        "http://[::]:8096/",
        // IPv4 & IPv6 multicast & broadcast
        "http://224.0.0.1/",
        "http://255.255.255.255/",
        "http://[ff02::1]/",
        // IPv4-mapped IPv6 bypass attempts for metadata / unspecified / multicast
        "http://[::ffff:169.254.169.254]/latest/meta-data/",
        "http://[::ffff:0.0.0.0]:8080/",
        "http://[::ffff:224.0.0.1]/",
    ];

    for u in unconditionally_blocked {
        assert!(
            policy.validate_url(u).is_err(),
            "expected URL to be unconditionally blocked by default: {}",
            u
        );
    }

    // Self-hosted LAN / Docker / CGNAT / loopback / public integrations work out of the box
    let allowed_by_default = [
        "http://emby:8096/emby/System/Info",
        "http://127.0.0.1:5572/rc/noop",
        "http://127.0.0.1:5244/api/public/settings",
        "http://[::1]:8096/",
        "http://10.0.0.1:8096/",
        "http://172.16.0.1:8096/",
        "http://172.31.255.254:8096/",
        "http://192.168.1.100:5244/",
        "http://100.64.0.1:8096/",
        "http://[fc00::1]:8096/",
        "http://[fd12:3456:789a::1]:8096/",
        "https://1.1.1.1/",
        "https://[2606:4700:4700::1111]/",
    ];

    for u in allowed_by_default {
        assert!(
            policy.validate_url(u).is_ok(),
            "expected self-hosted/public URL to be allowed by default: {}",
            u
        );
    }

    // Unconditional blocks cannot be bypassed even if listed in outbound_allowlist
    let permissive_allowlist = OutboundPolicy::from_entries(&[
        "169.254.169.254".to_string(),
        "fd00:ec2::254".to_string(),
        "metadata.google.internal".to_string(),
        "0.0.0.0".to_string(),
    ]);
    assert!(permissive_allowlist
        .validate_url("http://169.254.169.254/latest/meta-data/")
        .is_err());
    assert!(permissive_allowlist
        .validate_url("http://[fd00:ec2::254]/latest/meta-data/")
        .is_err());
    assert!(permissive_allowlist
        .validate_url("http://metadata.google.internal/computeMetadata/v1/")
        .is_err());
    assert!(permissive_allowlist
        .validate_url("http://0.0.0.0:8080/")
        .is_err());
}

#[test]
fn strict_mode_blocks_private_and_loopback_unless_allowlisted_while_keeping_metadata_blocked() {
    let strict_empty = OutboundPolicy::from_options(true, &[]);
    for blocked in [
        "http://127.0.0.1:5572/rc/noop",
        "http://2130706433/test",
        "http://[::1]:8096/",
        "http://10.0.0.1:8096/",
        "http://172.16.0.1:8096/",
        "http://192.168.1.100:5244/",
        "http://100.64.0.1/",
        "http://[fc00::1]/",
        "http://[::ffff:127.0.0.1]:8096/",
        "http://[::ffff:192.168.1.10]:5244/",
    ] {
        assert!(
            strict_empty.validate_url(blocked).is_err(),
            "expected private/loopback URL to be blocked in strict mode: {}",
            blocked
        );
    }

    let policy = OutboundPolicy::from_options(
        true,
        &[
            "192.168.1.0/24".to_string(),
            "10.0.5.10".to_string(),
            "fd00::/8".to_string(),
            "emby.local".to_string(),
            "*.lan".to_string(),
            // Overly broad /0 must be ignored
            "0.0.0.0/0".to_string(),
            "::/0".to_string(),
        ],
    );

    // Allowlisted LAN IP/CIDRs succeed
    assert!(policy.validate_url("http://192.168.1.50:8096/emby").is_ok());
    assert!(policy.validate_url("http://10.0.5.10:5572/rc/noop").is_ok());
    assert!(policy.validate_url("http://[fd00::42]:5244/").is_ok());

    // AWS IPv6 IMDSv2 remains unconditionally blocked even when fd00::/8 is allowlisted
    assert!(policy
        .validate_url("http://[fd00:ec2::254]/latest/meta-data/")
        .is_err());

    // Non-allowlisted private IPs remain blocked
    assert!(policy.validate_url("http://192.168.2.50:8096/").is_err());
    assert!(policy.validate_url("http://10.0.5.11:5572/").is_err());

    // Loopback and cloud metadata remain blocked in strict mode unless loopback is allowlisted
    assert!(policy.validate_url("http://127.0.0.1:8080/").is_err());
    assert!(policy.validate_url("http://[::1]:8080/").is_err());
    assert!(policy
        .validate_url("http://169.254.169.254/latest/meta-data/")
        .is_err());

    // Hostname allowlist permits private LAN IPs for that host...
    assert!(policy
        .check_ip("192.168.50.5".parse().unwrap(), Some("emby.local"))
        .is_ok());
    assert!(policy
        .check_ip("10.10.0.2".parse().unwrap(), Some("alist.lan"))
        .is_ok());
    // ...but NEVER lets an allowlisted hostname bypass metadata or loopback checks
    assert!(policy
        .check_ip("169.254.169.254".parse().unwrap(), Some("emby.local"))
        .is_err());
    assert!(policy
        .check_ip("127.0.0.1".parse().unwrap(), Some("emby.local"))
        .is_err());

    // Explicit admin override for loopback works in strict mode, while metadata stays blocked
    let explicit_policy = OutboundPolicy::from_options(
        true,
        &["127.0.0.1".to_string(), "169.254.169.254".to_string()],
    );
    assert!(explicit_policy
        .validate_url("http://127.0.0.1:5572/")
        .is_ok());
    assert!(explicit_policy
        .validate_url("http://169.254.169.254/")
        .is_err());
}

#[tokio::test]
async fn dns_rebinding_is_blocked_at_resolution_time_before_connecting() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = hits.clone();

    let server = tokio::spawn(async move {
        if let Ok((mut sock, _)) = listener.accept().await {
            hits_clone.fetch_add(1, Ordering::SeqCst);
            let _ = sock
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK")
                .await;
        }
    });

    // Default policy blocks DNS rebinding to cloud metadata (169.254.169.254)
    let default_policy = Arc::new(RwLock::new(OutboundPolicy::default()));
    let meta_calls = Arc::new(AtomicUsize::new(0));
    let meta_calls_clone = meta_calls.clone();
    let meta_resolver = ValidatingDnsResolver::with_lookup(default_policy.clone(), move |_host| {
        let calls = meta_calls_clone.clone();
        async move {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(vec![SocketAddr::new(
                IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
                0,
            )])
        }
    });
    let meta_client = reqwest::Client::builder()
        .no_proxy()
        .redirect(build_redirect_policy(default_policy.clone()))
        .dns_resolver(Arc::new(meta_resolver))
        .build()
        .unwrap();
    let meta_url = "http://rebind-meta.attacker.example/latest/meta-data/";
    assert!(default_policy.read().validate_url(meta_url).is_ok());
    let meta_err = meta_client.get(meta_url).send().await.unwrap_err();
    assert!(meta_calls.load(Ordering::SeqCst) >= 1);
    assert!(
        meta_err.is_connect() || meta_err.to_string().contains("禁止访问"),
        "unexpected metadata rebind error: {}",
        meta_err
    );

    // Strict policy blocks DNS rebinding to loopback before any TCP connection
    let strict_policy = Arc::new(RwLock::new(OutboundPolicy::from_options(true, &[])));
    let resolve_calls = Arc::new(AtomicUsize::new(0));
    let calls_clone = resolve_calls.clone();

    let resolver = ValidatingDnsResolver::with_lookup(strict_policy.clone(), move |_host| {
        let calls = calls_clone.clone();
        async move {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)])
        }
    });

    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(build_redirect_policy(strict_policy.clone()))
        .dns_resolver(Arc::new(resolver))
        .build()
        .unwrap();

    let url = format!("http://rebind.attacker.example:{}/secret", addr.port());
    assert!(strict_policy.read().validate_url(&url).is_ok());

    let err = client.get(&url).send().await.unwrap_err();
    assert!(
        resolve_calls.load(Ordering::SeqCst) >= 1,
        "custom DNS resolver should have been invoked"
    );
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "local listener must receive zero connections when DNS rebinds to loopback in strict mode"
    );
    assert!(
        err.is_connect() || err.to_string().contains("禁止访问"),
        "unexpected error: {}",
        err
    );

    server.abort();
}

#[test]
fn validate_proxy_url_enforces_schemes_metadata_and_strict_mode() {
    let default_policy = OutboundPolicy::default();

    // Supported proxy schemes (including embedded proxy credentials and self-hosted LAN/loopback)
    for ok in [
        "http://127.0.0.1:7890",
        "http://proxyuser:proxypass@127.0.0.1:7890",
        "https://proxy.example.com:8443",
        "socks5://192.168.1.50:1080",
        "socks5h://proxy.internal:1080",
        "http://localhost:7890",
    ] {
        assert!(
            default_policy.validate_proxy_url(ok).is_ok(),
            "expected proxy URL to be allowed in default mode: {}",
            ok
        );
    }

    // Disallowed schemes and unconditionally blocked cloud metadata / link-local / unspecified
    for bad in [
        "",
        "ftp://proxy.example.com:21",
        "file:///etc/passwd",
        "gopher://127.0.0.1:6379/_INFO",
        "http:///no-host",
        "http://169.254.169.254:80",
        "socks5://169.254.169.254:1080",
        "http://[::ffff:169.254.169.254]:80",
        "http://[fd00:ec2::254]:80",
        "http://metadata.google.internal:80",
        "http://0.0.0.0:7890",
    ] {
        assert!(
            default_policy.validate_proxy_url(bad).is_err(),
            "expected proxy URL to be rejected in default mode: {}",
            bad
        );
    }

    // Strict mode blocks loopback and private IPs unless explicitly allowlisted
    let strict_policy = OutboundPolicy::from_options(true, &[]);
    for blocked in [
        "http://127.0.0.1:7890",
        "http://user:pass@127.0.0.1:7890",
        "http://[::1]:7890",
        "http://localhost:7890",
        "http://sub.localhost:7890",
        "http://10.0.0.1:7890",
        "socks5://172.16.0.1:1080",
        "socks5h://192.168.1.10:1080",
    ] {
        assert!(
            strict_policy.validate_proxy_url(blocked).is_err(),
            "expected proxy URL to be blocked in strict mode: {}",
            blocked
        );
    }

    let strict_allowlisted =
        OutboundPolicy::from_options(true, &["192.168.1.10".to_string(), "localhost".to_string()]);
    assert!(strict_allowlisted
        .validate_proxy_url("socks5h://192.168.1.10:1080")
        .is_ok());
    assert!(strict_allowlisted
        .validate_proxy_url("http://localhost:7890")
        .is_ok());
    assert!(strict_allowlisted
        .validate_proxy_url("http://169.254.169.254:80")
        .is_err());
}

#[test]
fn parse_bool_str_handles_truthy_falsy_whitespace_case_and_invalid_values() {
    for truthy in [
        "1", "true", "yes", "on", "TRUE", "Yes", "On", "  true  ", "\t1\n", " yEs ", "\r\nON\t",
    ] {
        assert_eq!(
            parse_bool_str(truthy),
            Some(true),
            "expected truthy value for {:?}",
            truthy
        );
    }

    for falsy in [
        "0",
        "false",
        "no",
        "off",
        "FALSE",
        "No",
        "Off",
        "  false  ",
        "\t0\n",
        " nO ",
        "\r\nOFF\t",
    ] {
        assert_eq!(
            parse_bool_str(falsy),
            Some(false),
            "expected falsy value for {:?}",
            falsy
        );
    }

    for invalid in [
        "", "   ", "\t\n", "2", "-1", "y", "n", "t", "f", "enabled", "disabled", "truee", "false0",
        "maybe",
    ] {
        assert_eq!(
            parse_bool_str(invalid),
            None,
            "expected None for invalid bool {:?}",
            invalid
        );
    }
}

#[test]
fn from_config_and_env_with_overrides_strict_mode_and_falls_back_on_invalid_values() {
    // Env enables strict mode even when config disables it
    for truthy in ["1", "true", "YES", " on "] {
        let policy = OutboundPolicy::from_config_and_env_with(false, &[], |key| match key {
            BLOCK_PRIVATE_OUTBOUND_ENV => Some(truthy.to_string()),
            _ => None,
        });
        assert!(
            policy.validate_url("http://192.168.1.50:8096/").is_err(),
            "expected strict mode when env={:?}",
            truthy
        );
        assert!(policy.validate_url("http://127.0.0.1:5572/").is_err());
        assert!(policy.validate_url("https://api.example.com/hook").is_ok());
    }

    // Env disables strict mode even when config enables it, while metadata stays blocked
    for falsy in ["0", "false", "NO", " off "] {
        let policy = OutboundPolicy::from_config_and_env_with(true, &[], |key| match key {
            BLOCK_PRIVATE_OUTBOUND_ENV => Some(falsy.to_string()),
            _ => None,
        });
        assert!(
            policy.validate_url("http://192.168.1.50:8096/").is_ok(),
            "expected relaxed mode when env={:?}",
            falsy
        );
        assert!(policy.validate_url("http://127.0.0.1:5572/").is_ok());
        assert!(policy
            .validate_url("http://169.254.169.254/latest/meta-data/")
            .is_err());
        assert!(policy
            .validate_url("http://[fd00:ec2::254]/latest/meta-data/")
            .is_err());
        assert!(policy
            .validate_url("http://metadata.google.internal/computeMetadata/v1/")
            .is_err());
    }

    // Unset, blank, or invalid env values fall back to the config setting
    for fallback in [None, Some(""), Some("   "), Some("invalid"), Some("2")] {
        let strict_fallback =
            OutboundPolicy::from_config_and_env_with(true, &[], |key| match key {
                BLOCK_PRIVATE_OUTBOUND_ENV => fallback.map(str::to_string),
                _ => None,
            });
        assert!(
            strict_fallback
                .validate_url("http://192.168.1.50:8096/")
                .is_err(),
            "expected fallback to strict=true for env={:?}",
            fallback
        );

        let relaxed_fallback =
            OutboundPolicy::from_config_and_env_with(false, &[], |key| match key {
                BLOCK_PRIVATE_OUTBOUND_ENV => fallback.map(str::to_string),
                _ => None,
            });
        assert!(
            relaxed_fallback
                .validate_url("http://192.168.1.50:8096/")
                .is_ok(),
            "expected fallback to strict=false for env={:?}",
            fallback
        );
    }
}

#[test]
fn from_config_and_env_with_merges_allowlists_across_delimiters_and_preserves_metadata_blocks() {
    let config_entries = vec!["192.168.1.0/24".to_string(), "emby.local".to_string()];
    let env_allowlist = concat!(
        " 10.0.5.10 , *.lan ; 172.16.2.0/24\n",
        "fd00::/8, 0.0.0.0/0; ::/0\n",
        "169.254.169.254, fd00:ec2::254, metadata.google.internal, 0.0.0.0"
    );

    let policy =
        OutboundPolicy::from_config_and_env_with(false, &config_entries, |key| match key {
            BLOCK_PRIVATE_OUTBOUND_ENV => Some("true".to_string()),
            OUTBOUND_ALLOWLIST_ENV => Some(env_allowlist.to_string()),
            _ => None,
        });

    // Config entries remain active after merging with env entries
    assert!(policy.validate_url("http://192.168.1.42:8096/").is_ok());
    assert!(policy
        .check_ip("192.168.99.5".parse().unwrap(), Some("emby.local"))
        .is_ok());

    // Comma-, semicolon-, and newline-delimited env entries are all parsed
    assert!(policy.validate_url("http://10.0.5.10:5572/").is_ok());
    assert!(policy
        .check_ip("10.10.0.2".parse().unwrap(), Some("alist.lan"))
        .is_ok());
    assert!(policy.validate_url("http://172.16.2.20:8080/").is_ok());
    assert!(policy.validate_url("http://[fd00::42]:5244/").is_ok());

    // Non-allowlisted private IPs and loopback remain blocked because /0 entries are ignored
    assert!(policy.validate_url("http://10.0.5.11:5572/").is_err());
    assert!(policy.validate_url("http://172.16.3.1:8080/").is_err());
    assert!(policy.validate_url("http://127.0.0.1:8080/").is_err());

    // Unconditional metadata, link-local, and unspecified blocks cannot be bypassed via env
    assert!(policy
        .validate_url("http://169.254.169.254/latest/meta-data/")
        .is_err());
    assert!(policy
        .validate_url("http://[fd00:ec2::254]/latest/meta-data/")
        .is_err());
    assert!(policy
        .validate_url("http://metadata.google.internal/computeMetadata/v1/")
        .is_err());
    assert!(policy.validate_url("http://0.0.0.0:8080/").is_err());

    // Whitespace-only env allowlist does not disturb config entries
    let blank_env_policy =
        OutboundPolicy::from_config_and_env_with(true, &config_entries, |key| match key {
            OUTBOUND_ALLOWLIST_ENV => Some("  \t\n ".to_string()),
            _ => None,
        });
    assert!(blank_env_policy
        .validate_url("http://192.168.1.42:8096/")
        .is_ok());
    assert!(blank_env_policy
        .validate_url("http://10.0.5.10:5572/")
        .is_err());
}
