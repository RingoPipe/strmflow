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

#[test]
fn allowlist_parsing_and_matching_edge_cases() {
    use super::allowlist::{
        has_exact_host, matches_hostname, matches_ip_or_cidr, parse_allowlist_entry, AllowlistEntry,
    };

    // Empty, whitespace, invalid CIDRs, and malformed wildcards return None.
    for invalid in [
        "",
        "   ",
        "0.0.0.0/0",
        "::/0",
        "10.0.0.0/33",
        "fd00::/129",
        "10.0.0.0/abc",
        "not-an-ip/24",
        "*",
        "*.",
        "*.*.lan",
        "a*b.lan",
        "host with space",
    ] {
        assert_eq!(
            parse_allowlist_entry(invalid),
            None,
            "expected None for invalid allowlist entry {:?}",
            invalid
        );
    }

    // Bare "." normalizes to an empty host entry that never matches any real hostname.
    if let Some(dot_entry) = parse_allowlist_entry(".") {
        assert!(!matches_hostname(&[dot_entry], "example.com"));
    }

    // Valid CIDR /32, /128, bracketed IPv6 CIDR, host-bits masking, IPv4-mapped IPv6, and suffixes.
    let v4_single = parse_allowlist_entry("10.0.0.5/32").unwrap();
    assert!(matches_ip_or_cidr(
        std::slice::from_ref(&v4_single),
        "10.0.0.5".parse().unwrap()
    ));
    assert!(!matches_ip_or_cidr(
        &[v4_single],
        "10.0.0.6".parse().unwrap()
    ));

    let v4_masked = parse_allowlist_entry("192.168.10.99/24").unwrap();
    assert!(matches_ip_or_cidr(
        &[v4_masked],
        "192.168.10.1".parse().unwrap()
    ));

    let v6_single = parse_allowlist_entry("[fd00::7]/128").unwrap();
    assert!(matches_ip_or_cidr(
        std::slice::from_ref(&v6_single),
        "fd00::7".parse().unwrap()
    ));
    assert!(!matches_ip_or_cidr(
        &[v6_single],
        "fd00::8".parse().unwrap()
    ));

    let mapped = parse_allowlist_entry("[::ffff:192.168.1.5]").unwrap();
    assert_eq!(mapped, AllowlistEntry::Ip("192.168.1.5".parse().unwrap()));

    let dot_suffix = parse_allowlist_entry(".LAN.").unwrap();
    let star_suffix = parse_allowlist_entry("*.Home.Internal.").unwrap();
    let exact_host = parse_allowlist_entry("EMBY.LOCAL.").unwrap();
    let entries = vec![dot_suffix, star_suffix, exact_host];

    assert!(matches_hostname(&entries, "nas.lan"));
    assert!(matches_hostname(&entries, "a.b.lan"));
    assert!(!matches_hostname(&entries, "lan"));
    assert!(!matches_hostname(&entries, "my-lan"));
    assert!(matches_hostname(&entries, "plex.home.internal"));
    assert!(matches_hostname(&entries, "emby.local"));
    assert!(has_exact_host(&entries, "emby.local"));
    assert!(!has_exact_host(&entries, "nas.lan"));
}

#[test]
fn ip_canonicalization_classification_and_metadata_hostname_boundaries() {
    use super::ip::{canonicalize_ip, classify_ip, is_blocked_metadata_hostname, IpClass};

    // Deprecated IPv4-compatible IPv6 canonicalizes to IPv4, while :: and ::1 remain IPv6.
    assert_eq!(
        canonicalize_ip("::10.0.0.1".parse().unwrap()),
        "10.0.0.1".parse::<IpAddr>().unwrap()
    );
    assert_eq!(
        canonicalize_ip("::169.254.169.254".parse().unwrap()),
        "169.254.169.254".parse::<IpAddr>().unwrap()
    );
    assert_eq!(
        canonicalize_ip("::".parse().unwrap()),
        "::".parse::<IpAddr>().unwrap()
    );
    assert_eq!(
        canonicalize_ip("::1".parse().unwrap()),
        "::1".parse::<IpAddr>().unwrap()
    );

    let cases = [
        ("0.0.0.0", IpClass::Unspecified),
        ("0.255.255.255", IpClass::Unspecified),
        ("127.0.0.1", IpClass::Loopback),
        ("127.255.255.254", IpClass::Loopback),
        ("169.254.0.0", IpClass::LinkLocalOrMetadata),
        ("169.254.169.254", IpClass::LinkLocalOrMetadata),
        ("224.0.0.1", IpClass::Multicast),
        ("239.255.255.255", IpClass::Multicast),
        ("10.0.0.1", IpClass::PrivateOrLocal),
        ("172.16.0.1", IpClass::PrivateOrLocal),
        ("172.31.255.254", IpClass::PrivateOrLocal),
        ("172.15.255.254", IpClass::Public),
        ("172.32.0.1", IpClass::Public),
        ("100.64.0.1", IpClass::PrivateOrLocal),
        ("100.127.255.254", IpClass::PrivateOrLocal),
        ("100.63.255.254", IpClass::Public),
        ("100.128.0.1", IpClass::Public),
        ("240.0.0.1", IpClass::Reserved),
        ("255.255.255.255", IpClass::Reserved),
        ("192.0.0.1", IpClass::Reserved),
        ("192.0.2.1", IpClass::Reserved),
        ("192.0.1.1", IpClass::Public),
        ("198.18.0.1", IpClass::Reserved),
        ("198.19.255.254", IpClass::Reserved),
        ("198.17.0.1", IpClass::Public),
        ("198.20.0.1", IpClass::Public),
        ("198.51.100.1", IpClass::Reserved),
        ("203.0.113.1", IpClass::Reserved),
        ("::", IpClass::Unspecified),
        ("::1", IpClass::Loopback),
        ("ff02::1", IpClass::Multicast),
        ("fd00:ec2::254", IpClass::LinkLocalOrMetadata),
        ("fe80::1", IpClass::LinkLocalOrMetadata),
        ("febf::1", IpClass::LinkLocalOrMetadata),
        ("fec0::1", IpClass::Public),
        ("fc00::1", IpClass::PrivateOrLocal),
        ("fdff::1", IpClass::PrivateOrLocal),
        ("2001:db8::1", IpClass::Reserved),
        ("2001:db9::1", IpClass::Public),
    ];
    for (raw, expected) in cases {
        assert_eq!(
            classify_ip(raw.parse().unwrap()),
            expected,
            "unexpected IpClass for {}",
            raw
        );
    }

    assert!(is_blocked_metadata_hostname("metadata.google.internal"));
    assert!(is_blocked_metadata_hostname("sub.metadata.google.internal"));
    assert!(is_blocked_metadata_hostname("metadata.goog"));
    assert!(is_blocked_metadata_hostname("v1.metadata.goog"));
    assert!(is_blocked_metadata_hostname("metadata.azure.internal"));
    assert!(is_blocked_metadata_hostname("metadata.aws.internal"));
    assert!(!is_blocked_metadata_hostname("notmetadata.goog"));
}

#[test]
fn truncate_body_for_log_handles_newlines_limits_and_multibyte_utf8() {
    assert_eq!(
        truncate_body_for_log("hello\r\nworld\n", 50),
        "hello  world "
    );
    assert_eq!(truncate_body_for_log("exact", 5), "exact");
    assert_eq!(truncate_body_for_log("exceed", 5), "excee...(truncated)");
    assert_eq!(truncate_body_for_log("", 0), "");
    assert_eq!(truncate_body_for_log("a", 0), "...(truncated)");
    assert_eq!(
        truncate_body_for_log("中文内容\n测试🎬完成", 6),
        "中文内容 测...(truncated)"
    );
}

#[test]
fn check_ip_and_url_validation_cover_strict_localhost_metadata_and_proxy_obfuscation() {
    let default_policy = OutboundPolicy::default();

    // Metadata hostname is rejected even when paired with a public IP.
    assert!(default_policy
        .check_ip("8.8.8.8".parse().unwrap(), Some("metadata.aws.internal"))
        .is_err());

    // Uppercase schemes and control characters.
    assert!(default_policy
        .validate_url("HTTP://93.184.216.34/hook")
        .is_ok());
    assert!(default_policy
        .validate_url("HTTPS://api.example.com/hook")
        .is_ok());
    assert!(default_policy
        .validate_url("http://example.com/\tbad")
        .is_err());
    assert!(default_policy.validate_url("http://").is_err());
    assert!(default_policy.validate_url(r"http://\evil").is_err());
    assert!(default_policy
        .validate_url("http://v1.metadata.goog/computeMetadata/v1/")
        .is_err());

    // Proxy URL scheme casing, control chars, missing authority, and decimal/hex IPv4 obfuscation.
    assert!(default_policy
        .validate_proxy_url("SOCKS5://192.168.1.50:1080")
        .is_ok());
    assert!(default_policy
        .validate_proxy_url("SOCKS5H://proxy.example.com:1080")
        .is_ok());
    assert!(default_policy
        .validate_proxy_url("socks5://[::1]:1080")
        .is_ok());
    for bad_proxy in [
        "socks5://",
        "socks5:///no-host",
        "socks5://proxy.example.com\n:1080",
        "socks5h://0xa9fea9fe:80",
        "socks5://2852039166:80",
        "http://metadata.aws.internal:80",
        "http://metadata.azure.internal:80",
    ] {
        assert!(
            default_policy.validate_proxy_url(bad_proxy).is_err(),
            "expected proxy URL to be rejected: {}",
            bad_proxy
        );
    }

    // Strict mode: wildcard *.localhost does NOT allow loopback; only exact `localhost` does.
    let wildcard_localhost = OutboundPolicy::from_options(true, &["*.localhost".to_string()]);
    assert!(wildcard_localhost
        .check_ip(IpAddr::V4(Ipv4Addr::LOCALHOST), Some("sub.localhost"))
        .is_err());
    assert!(wildcard_localhost
        .check_ip(IpAddr::V4(Ipv4Addr::LOCALHOST), Some("localhost"))
        .is_err());

    let exact_localhost = OutboundPolicy::from_options(true, &["localhost".to_string()]);
    assert!(exact_localhost
        .check_ip(IpAddr::V4(Ipv4Addr::LOCALHOST), Some("localhost"))
        .is_ok());
    assert!(exact_localhost
        .check_ip(IpAddr::V4(Ipv4Addr::LOCALHOST), Some("sub.localhost"))
        .is_err());

    // Strict mode: IPv4-mapped IPv6 matches allowlisted IPv4 CIDR after canonicalization.
    let v4_cidr_policy = OutboundPolicy::from_options(true, &["192.168.1.0/24".to_string()]);
    assert!(v4_cidr_policy
        .check_ip("::ffff:192.168.1.42".parse().unwrap(), None)
        .is_ok());
    assert!(v4_cidr_policy
        .validate_proxy_url("socks5://2130706433:1080")
        .is_err());
}

#[tokio::test]
async fn validating_dns_resolver_handles_errors_empty_results_and_mixed_addresses() {
    use reqwest::dns::Resolve;

    let strict_policy = Arc::new(RwLock::new(OutboundPolicy::from_options(true, &[])));

    // Underlying lookup IO error propagates.
    let err_resolver = ValidatingDnsResolver::with_lookup(strict_policy.clone(), |_host| async {
        Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "nxdomain",
        ))
    });
    let name: reqwest::dns::Name = "missing.example".parse().unwrap();
    let io_err = err_resolver.resolve(name).await.err().unwrap();
    assert!(io_err.to_string().contains("nxdomain"));

    // Empty address list is rejected with AddrNotAvailable message.
    let empty_resolver =
        ValidatingDnsResolver::with_lookup(strict_policy.clone(), |_host| async { Ok(Vec::new()) });
    let name: reqwest::dns::Name = "empty.example".parse().unwrap();
    let empty_err = empty_resolver.resolve(name).await.err().unwrap();
    assert!(empty_err.to_string().contains("DNS 解析未返回"));

    // Mixed public + blocked private IP rejects the entire resolution.
    let mixed_resolver = ValidatingDnsResolver::with_lookup(strict_policy.clone(), |_host| async {
        Ok(vec![
            SocketAddr::new("93.184.216.34".parse().unwrap(), 0),
            SocketAddr::new("10.0.0.5".parse().unwrap(), 0),
        ])
    });
    let name: reqwest::dns::Name = "mixed.example".parse().unwrap();
    let mixed_err = mixed_resolver.resolve(name).await.err().unwrap();
    assert!(mixed_err.to_string().contains("禁止访问"));

    // All-public address list succeeds and preserves order.
    let ok_resolver = ValidatingDnsResolver::with_lookup(strict_policy, |_host| async {
        Ok(vec![
            SocketAddr::new("93.184.216.34".parse().unwrap(), 0),
            SocketAddr::new("1.1.1.1".parse().unwrap(), 0),
        ])
    });
    let name: reqwest::dns::Name = "public.example".parse().unwrap();
    let resolved: Vec<SocketAddr> = ok_resolver.resolve(name).await.unwrap().collect();
    assert_eq!(resolved.len(), 2);
    assert_eq!(resolved[0].ip(), "93.184.216.34".parse::<IpAddr>().unwrap());
    assert_eq!(resolved[1].ip(), "1.1.1.1".parse::<IpAddr>().unwrap());
}

#[tokio::test]
async fn build_redirect_policy_blocks_ssrf_and_excessive_hops_while_allowing_safe_hops() {
    use tokio::io::AsyncReadExt;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://127.0.0.1:{}", addr.port());
    let base_for_server = base.clone();

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let base_url = base_for_server.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");
                let resp = match path {
                    "/to-meta" => "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/latest/meta-data/\r\nContent-Length: 0\r\n\r\n".to_string(),
                    "/to-cred" => format!("HTTP/1.1 302 Found\r\nLocation: http://user:pass@127.0.0.1:{}/hop-2\r\nContent-Length: 0\r\n\r\n", addr.port()),
                    "/to-file" => "HTTP/1.1 302 Found\r\nLocation: file:///etc/passwd\r\nContent-Length: 0\r\n\r\n".to_string(),
                    "/hop-1" => format!("HTTP/1.1 302 Found\r\nLocation: {}/hop-2\r\nContent-Length: 0\r\n\r\n", base_url),
                    "/hop-2" => "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK".to_string(),
                    p if p.starts_with("/loop/") => {
                        let idx: usize = p.trim_start_matches("/loop/").parse().unwrap_or(0);
                        format!(
                            "HTTP/1.1 302 Found\r\nLocation: {}/loop/{}\r\nContent-Length: 0\r\n\r\n",
                            base_url,
                            idx + 1
                        )
                    }
                    _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_string(),
                };
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });

    let policy = Arc::new(RwLock::new(OutboundPolicy::default()));
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(build_redirect_policy(policy))
        .build()
        .unwrap();

    // Redirect to metadata IP is blocked.
    let meta_err = client
        .get(format!("{}/to-meta", base))
        .send()
        .await
        .unwrap_err();
    assert!(format!("{:#}", anyhow::Error::from(meta_err)).contains("禁止访问"));

    // Redirect to URL with embedded credentials is blocked by policy.
    let cred_err = client
        .get(format!("{}/to-cred", base))
        .send()
        .await
        .unwrap_err();
    assert!(format!("{:#}", anyhow::Error::from(cred_err)).contains("内嵌凭据"));

    // Non-HTTP redirect scheme is never followed by reqwest.
    let file_resp = client
        .get(format!("{}/to-file", base))
        .send()
        .await
        .unwrap();
    assert_eq!(file_resp.status(), reqwest::StatusCode::FOUND);

    // Redirect chain exceeding MAX_REDIRECT_HOPS is blocked.
    let loop_err = client
        .get(format!("{}/loop/0", base))
        .send()
        .await
        .unwrap_err();
    assert!(format!("{:#}", anyhow::Error::from(loop_err)).contains("重定向次数超过上限"));

    // Safe redirect within hop limit succeeds.
    let ok_resp = client.get(format!("{}/hop-1", base)).send().await.unwrap();
    assert_eq!(ok_resp.status(), reqwest::StatusCode::OK);
    assert_eq!(ok_resp.text().await.unwrap(), "OK");

    server.abort();
}

#[test]
fn http_origin_matches_handles_ports_casing_ipv6_whitespace_and_invalid_urls() {
    // Equivalent origins with implicit vs explicit default ports and differing case/path/query.
    for (a, b) in [
        ("http://example.com/a", "http://example.com:80/b?x=1#frag"),
        ("https://example.com/a", "https://example.com:443/b"),
        ("HTTP://EXAMPLE.COM/a", "http://example.com/b"),
        (
            "  https://Example.Com:8443/path  ",
            "https://example.com:8443/other",
        ),
        ("http://[::1]:8080/a", "http://[::1]:8080/b"),
        ("http://[2001:DB8::1]/a", "http://[2001:db8::1]:80/b"),
        ("https://user:pass@example.com/a", "https://example.com/b"),
    ] {
        assert!(
            http_origin_matches(a, b),
            "expected matching origins for {:?} and {:?}",
            a,
            b
        );
    }

    // Mismatched scheme, port, host, non-HTTP schemes, and malformed/control-char URLs.
    for (a, b) in [
        ("http://example.com/a", "https://example.com/a"),
        ("http://example.com:8080/a", "http://example.com:80/a"),
        ("https://example.com:80/a", "http://example.com:80/a"),
        ("https://a.example.com/a", "https://b.example.com/a"),
        ("http://[::1]:8080/a", "http://[::1]:8081/a"),
        ("ftp://example.com/a", "ftp://example.com/a"),
        ("ws://example.com/a", "ws://example.com/a"),
        ("", "http://example.com/a"),
        ("   ", "   "),
        ("not-a-url", "not-a-url"),
        ("http://example.com\n/a", "http://example.com/a"),
        ("http://example.com/a", "http://example.com/\ta"),
    ] {
        assert!(
            !http_origin_matches(a, b),
            "expected non-matching origins for {:?} and {:?}",
            a,
            b
        );
    }
}

#[test]
fn ipv6_mapped_and_compatible_cidr_and_allowlist_boundary_checks() {
    use super::allowlist::{matches_hostname, matches_ip_or_cidr, parse_allowlist_entry};
    use super::ip::{classify_ip, is_blocked_metadata_hostname, IpClass};

    // Strict mode: IPv4-mapped IPv6 matches an explicit IPv6 CIDR via the non-canonical fallback.
    let v6_mapped_cidr =
        OutboundPolicy::from_options(true, &["::ffff:192.168.1.0/120".to_string()]);
    assert!(v6_mapped_cidr
        .check_ip("::ffff:192.168.1.42".parse().unwrap(), None)
        .is_ok());
    assert!(v6_mapped_cidr
        .check_ip("::ffff:192.168.2.42".parse().unwrap(), None)
        .is_err());

    // Deprecated IPv4-compatible IPv6 canonicalizes to IPv4 for private, loopback, metadata, and unspecified checks.
    let strict_v4_allow = OutboundPolicy::from_options(true, &["192.168.1.0/24".to_string()]);
    assert!(strict_v4_allow
        .check_ip("::192.168.1.5".parse().unwrap(), None)
        .is_ok());
    assert!(strict_v4_allow
        .check_ip("::10.0.0.1".parse().unwrap(), None)
        .is_err());
    assert!(strict_v4_allow
        .check_ip("::127.0.0.1".parse().unwrap(), None)
        .is_err());
    assert!(strict_v4_allow
        .check_ip("::169.254.169.254".parse().unwrap(), None)
        .is_err());
    assert!(strict_v4_allow
        .check_ip("::0.0.0.2".parse().unwrap(), None)
        .is_err());

    // CIDR /1 boundaries, whitespace around '/', cross-family non-matching, and invalid dot-suffix wildcards.
    let v4_half = parse_allowlist_entry(" 128.0.0.0 / 1 ").unwrap();
    assert!(matches_ip_or_cidr(
        std::slice::from_ref(&v4_half),
        "192.168.1.1".parse().unwrap()
    ));
    assert!(!matches_ip_or_cidr(
        std::slice::from_ref(&v4_half),
        "10.0.0.1".parse().unwrap()
    ));
    assert!(!matches_ip_or_cidr(&[v4_half], "fd00::1".parse().unwrap()));

    let v6_half = parse_allowlist_entry(" 8000:: / 1 ").unwrap();
    assert!(matches_ip_or_cidr(
        std::slice::from_ref(&v6_half),
        "fd00::1".parse().unwrap()
    ));
    assert!(!matches_ip_or_cidr(
        std::slice::from_ref(&v6_half),
        "2001:db8::1".parse().unwrap()
    ));
    assert!(!matches_ip_or_cidr(
        &[v6_half],
        "192.168.1.1".parse().unwrap()
    ));

    assert_eq!(parse_allowlist_entry(".*.lan"), None);
    assert_eq!(parse_allowlist_entry(".a*b.lan"), None);
    let suffix = parse_allowlist_entry(".lan").unwrap();
    assert!(!matches_hostname(&[suffix], ".lan"));

    // Additional IPv4/IPv6 range edge boundaries and metadata hostname suffix boundaries.
    for (raw, expected) in [
        ("9.255.255.255", IpClass::Public),
        ("10.255.255.255", IpClass::PrivateOrLocal),
        ("11.0.0.0", IpClass::Public),
        ("169.253.255.255", IpClass::Public),
        ("169.255.0.0", IpClass::Public),
        ("192.167.255.255", IpClass::Public),
        ("192.169.0.0", IpClass::Public),
        ("223.255.255.255", IpClass::Public),
        ("fbff:ffff::1", IpClass::Public),
        ("fe00::1", IpClass::Public),
        ("fe7f::1", IpClass::Public),
        ("ff00::", IpClass::Multicast),
    ] {
        assert_eq!(classify_ip(raw.parse().unwrap()), expected, "ip={}", raw);
    }
    assert!(!is_blocked_metadata_hostname("notmetadata.google.internal"));
    assert!(!is_blocked_metadata_hostname("sub.metadata.aws.internal"));
    assert!(!is_blocked_metadata_hostname("sub.metadata.azure.internal"));
}

#[test]
fn validate_url_and_proxy_url_trailing_dot_and_socks5_ipv6_edge_cases() {
    let default_policy = OutboundPolicy::default();
    let strict_policy = OutboundPolicy::from_options(true, &[]);

    for bad_url in [
        "http://metadata.aws.internal./latest",
        "http://metadata.azure.internal./metadata",
        "http://.../",
    ] {
        assert!(
            default_policy.validate_url(bad_url).is_err(),
            "expected validate_url to reject {}",
            bad_url
        );
    }

    for bad_proxy in [
        "http://.../",
        "socks5://[::ffff:169.254.169.254]:1080",
        "socks5h://[fd00:ec2::254]:1080",
        "socks5://0.0.0.0:1080",
        "socks5://metadata.google.internal.:1080",
    ] {
        assert!(
            default_policy.validate_proxy_url(bad_proxy).is_err(),
            "expected default validate_proxy_url to reject {}",
            bad_proxy
        );
    }

    // Strict mode catches trailing-dot localhost proxy targets.
    assert!(strict_policy
        .validate_proxy_url("socks5://localhost.:1080")
        .is_err());
    assert!(strict_policy
        .validate_proxy_url("http://sub.localhost.:7890")
        .is_err());
}

#[tokio::test]
async fn dns_resolver_live_policy_update_and_exact_redirect_hop_boundary() {
    use reqwest::dns::Resolve;
    use tokio::io::AsyncReadExt;

    // Live policy switch from relaxed to strict immediately blocks private IPs on the same resolver.
    let policy = Arc::new(RwLock::new(OutboundPolicy::default()));
    let resolver = ValidatingDnsResolver::with_lookup(policy.clone(), |_host| async {
        Ok(vec![SocketAddr::new(
            "::ffff:192.168.1.20".parse().unwrap(),
            0,
        )])
    });

    let name: reqwest::dns::Name = "lan.example".parse().unwrap();
    assert!(resolver.resolve(name).await.is_ok());

    *policy.write() = OutboundPolicy::from_options(true, &[]);
    let name: reqwest::dns::Name = "lan.example".parse().unwrap();
    assert!(resolver.resolve(name).await.is_err());

    // Metadata hostname is rejected even when DNS returns a public IP.
    let meta_resolver = ValidatingDnsResolver::with_lookup(policy.clone(), |_host| async {
        Ok(vec![SocketAddr::new("93.184.216.34".parse().unwrap(), 0)])
    });
    let meta_name: reqwest::dns::Name = "metadata.google.internal".parse().unwrap();
    assert!(meta_resolver.resolve(meta_name).await.is_err());

    // Exact MAX_REDIRECT_HOPS boundary: MAX_REDIRECT_HOPS - 1 redirects succeed, MAX_REDIRECT_HOPS fails.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://127.0.0.1:{}", addr.port());
    let base_for_server = base.clone();

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let base_url = base_for_server.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");
                let resp = if let Some(rest) = path.strip_prefix("/chain/") {
                    let remaining: usize = rest.parse().unwrap_or(0);
                    if remaining == 0 {
                        "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nDONE".to_string()
                    } else {
                        format!(
                            "HTTP/1.1 302 Found\r\nLocation: {}/chain/{}\r\nContent-Length: 0\r\n\r\n",
                            base_url,
                            remaining - 1
                        )
                    }
                } else {
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_string()
                };
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });

    let redirect_policy = Arc::new(RwLock::new(OutboundPolicy::default()));
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(build_redirect_policy(redirect_policy))
        .build()
        .unwrap();

    let ok_resp = client
        .get(format!("{}/chain/{}", base, MAX_REDIRECT_HOPS - 1))
        .send()
        .await
        .unwrap();
    assert_eq!(ok_resp.status(), reqwest::StatusCode::OK);
    assert_eq!(ok_resp.text().await.unwrap(), "DONE");

    let err = client
        .get(format!("{}/chain/{}", base, MAX_REDIRECT_HOPS))
        .send()
        .await
        .unwrap_err();
    assert!(format!("{:#}", anyhow::Error::from(err)).contains("重定向次数超过上限"));

    server.abort();
}

#[tokio::test]
async fn hardened_ssrf_boundaries_cover_alibaba_imds_ipv6_transitions_localhost_and_prelookup() {
    use super::allowlist::parse_allowlist_entry;
    use super::ip::{classify_ip, IpClass};
    use reqwest::dns::Resolve;

    let default_policy = OutboundPolicy::default();
    let strict_policy = OutboundPolicy::from_options(true, &[]);

    // Alibaba Cloud IMDS (100.100.100.200) is unconditionally blocked even in default mode.
    assert_eq!(
        classify_ip("100.100.100.200".parse().unwrap()),
        IpClass::LinkLocalOrMetadata
    );
    assert!(default_policy
        .validate_url("http://100.100.100.200/latest/meta-data/")
        .is_err());
    let cgnat_allow = OutboundPolicy::from_options(true, &["100.64.0.0/10".to_string()]);
    assert!(cgnat_allow
        .validate_url("http://100.100.100.200/latest/meta-data/")
        .is_err());

    // IPv4-embedding IPv6 transition prefixes (NAT64, IPv4-translated, 6to4) classify by embedded IPv4.
    for (ip_str, expected) in [
        ("64:ff9b::169.254.169.254", IpClass::LinkLocalOrMetadata),
        ("64:ff9b::100.100.100.200", IpClass::LinkLocalOrMetadata),
        ("64:ff9b::127.0.0.1", IpClass::Loopback),
        ("64:ff9b::10.0.0.1", IpClass::PrivateOrLocal),
        ("64:ff9b::93.184.216.34", IpClass::Public),
        ("64:ff9b:1::1", IpClass::PrivateOrLocal),
        ("::ffff:0:169.254.169.254", IpClass::LinkLocalOrMetadata),
        ("::ffff:0:10.0.0.1", IpClass::PrivateOrLocal),
        ("2002:a9fe:a9fe::1", IpClass::LinkLocalOrMetadata),
        ("2002:7f00:0001::1", IpClass::Loopback),
        ("2002:0a00:0001::1", IpClass::PrivateOrLocal),
        ("2002:5db8:d822::1", IpClass::Public),
        ("100::1", IpClass::Reserved),
        ("2001::1", IpClass::Reserved),
        ("2001:2::1", IpClass::Reserved),
    ] {
        assert_eq!(
            classify_ip(ip_str.parse().unwrap()),
            expected,
            "unexpected IpClass for {}",
            ip_str
        );
    }

    for blocked_default in [
        "http://[64:ff9b::169.254.169.254]/latest/meta-data/",
        "http://[::ffff:0:169.254.169.254]/latest/meta-data/",
        "http://[2002:a9fe:a9fe::1]/latest/meta-data/",
        "http://[100::1]/",
        "http://[2001::1]/",
        "http://[2001:2::1]/",
    ] {
        assert!(
            default_policy.validate_url(blocked_default).is_err(),
            "expected default policy to block {}",
            blocked_default
        );
    }

    for blocked_strict in [
        "http://[64:ff9b::127.0.0.1]/",
        "http://[64:ff9b::10.0.0.1]/",
        "http://[64:ff9b:1::1]/",
        "http://[2002:7f00:0001::1]/",
        "http://[2002:0a00:0001::1]/",
        "http://localhost:8080/",
        "http://sub.localhost:8080/",
        "http://LOCALHOST.:8080/",
    ] {
        assert!(
            strict_policy.validate_url(blocked_strict).is_err(),
            "expected strict policy to block {}",
            blocked_strict
        );
    }

    // Exact allowlisted localhost still passes validate_url in strict mode.
    let allow_localhost = OutboundPolicy::from_options(true, &["localhost".to_string()]);
    assert!(allow_localhost
        .validate_url("http://localhost:8080/")
        .is_ok());
    assert!(allow_localhost
        .validate_url("http://sub.localhost:8080/")
        .is_err());

    // Empty dot-only and control-char allowlist entries are rejected.
    assert_eq!(parse_allowlist_entry("."), None);
    assert_eq!(parse_allowlist_entry("..."), None);
    assert_eq!(parse_allowlist_entry("bad\0host"), None);
    assert_eq!(parse_allowlist_entry("bad\rhost"), None);

    // ValidatingDnsResolver short-circuits blocked metadata hostnames without invoking lookup.
    let lookup_calls = Arc::new(AtomicUsize::new(0));
    let lookup_calls_cb = Arc::clone(&lookup_calls);
    let resolver = ValidatingDnsResolver::with_lookup(
        Arc::new(RwLock::new(OutboundPolicy::default())),
        move |_host| {
            let calls = Arc::clone(&lookup_calls_cb);
            async move {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(vec![SocketAddr::new("93.184.216.34".parse().unwrap(), 0)])
            }
        },
    );
    let name: reqwest::dns::Name = "metadata.google.internal.".parse().unwrap();
    assert!(resolver.resolve(name).await.is_err());
    assert_eq!(lookup_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn hardened_parser_differential_allowlist_and_log_sanitization_invariants() {
    use super::allowlist::parse_allowlist_entry;
    use super::ip::{classify_ip, IpClass};

    let default_policy = OutboundPolicy::default();
    let strict_policy = OutboundPolicy::from_options(true, &[]);

    // SOCKS5 backslash parser-differential bypasses must be rejected even when
    // the pre-backslash prefix looks like a harmless public host.
    for bypass_proxy in [
        r"socks5://good.example.com\@169.254.169.254:1080",
        r"socks5h://good.example.com\@169.254.169.254:1080",
        r"socks5://good.example.com\@127.0.0.1:1080",
        r"socks5://good.example.com\169.254.169.254:1080",
        "socks5://proxy.example.com:0",
        "http://proxy.example.com:0",
        "http://169.254.169.254..:80/",
        "socks5://169.254.169.254..:1080",
        "http://.example.com:80/",
        "http://a..b.example.com:80/",
    ] {
        assert!(
            default_policy.validate_proxy_url(bypass_proxy).is_err(),
            "expected validate_proxy_url to reject {}",
            bypass_proxy
        );
    }

    assert!(strict_policy
        .validate_proxy_url(r"socks5://good.example.com\@10.0.0.1:1080")
        .is_err());

    // Port 0 and empty-label / double-trailing-dot hosts must be rejected by validate_url.
    for bad_url in [
        "http://example.com:0/hook",
        "https://93.184.216.34:0/hook",
        "http://169.254.169.254../latest/meta-data/",
        "http://127.0.0.1../",
        "http://.example.com/",
        "http://foo..bar.example.com/",
    ] {
        assert!(
            default_policy.validate_url(bad_url).is_err(),
            "expected validate_url to reject {}",
            bad_url
        );
    }

    // Wildcard suffix allowlist entries reject whitespace, control chars, empty labels, and unbalanced brackets.
    for bad_entry in [
        "*..lan",
        "..lan",
        "*.a..b",
        ".a..b",
        "*.bad host",
        ".bad host",
        "*.bad\0host",
        "*.bad\rhost",
        ".bad\nhost",
        "[fd00::1",
        "fd00::1]",
        "[fd00::/8",
        "fd00::]/8",
        "[[fd00::1]]",
    ] {
        assert_eq!(
            parse_allowlist_entry(bad_entry),
            None,
            "expected None for malformed allowlist entry {:?}",
            bad_entry
        );
    }

    // Direct classify_ip (without canonicalize_ip) still classifies IPv4-mapped/compatible IPv6 and 192.88.99.0/24 safely.
    assert_eq!(
        classify_ip("::ffff:169.254.169.254".parse().unwrap()),
        IpClass::LinkLocalOrMetadata
    );
    assert_eq!(
        classify_ip("::ffff:127.0.0.1".parse().unwrap()),
        IpClass::Loopback
    );
    assert_eq!(
        classify_ip("::ffff:10.0.0.1".parse().unwrap()),
        IpClass::PrivateOrLocal
    );
    assert_eq!(
        classify_ip("::169.254.169.254".parse().unwrap()),
        IpClass::LinkLocalOrMetadata
    );
    assert_eq!(
        classify_ip("192.88.99.1".parse().unwrap()),
        IpClass::Reserved
    );
    assert!(default_policy.validate_url("http://192.88.99.1/").is_err());

    // Log body truncation neutralizes ANSI escape and NUL/control characters.
    assert_eq!(
        truncate_body_for_log("ok\x1b[31mred\x00\x07\x7fend", 64),
        "ok [31mred   end"
    );
}
