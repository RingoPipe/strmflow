mod common;

use axum::{
    extract::{Path as AxumPath, State},
    http::{header, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Router,
};
use chrono::{Local, TimeZone, Utc};
use common::TestHarness;
use parking_lot::{Mutex, RwLock};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use strmflow::integrations::IntegrationDispatcher;
use strmflow::models::{
    WorkflowDefinition, WorkflowEdge, WorkflowErrorPolicy, WorkflowNode, WorkflowRunRecord,
};
use strmflow::outbound::{
    build_redirect_policy, truncate_body_for_log, OutboundPolicy, MAX_REDIRECT_HOPS,
};
use strmflow::workflow::{
    cron_matches_local, execute_workflow, tick_cron_workflows_with_loaded, validate_cron_expr,
    validate_workflow_dag,
};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn make_node(id: &str, kind: &str, config: Value, on_error: WorkflowErrorPolicy) -> WorkflowNode {
    WorkflowNode {
        id: id.to_string(),
        kind: kind.to_string(),
        label: format!("Label-{}", id),
        x: 0.0,
        y: 0.0,
        config,
        on_error,
    }
}

fn make_edge(id: &str, source: &str, source_port: &str, target: &str) -> WorkflowEdge {
    WorkflowEdge {
        id: id.to_string(),
        source: source.to_string(),
        source_port: source_port.to_string(),
        target: target.to_string(),
    }
}

fn make_workflow(
    id: &str,
    name: &str,
    nodes: Vec<WorkflowNode>,
    edges: Vec<WorkflowEdge>,
) -> WorkflowDefinition {
    WorkflowDefinition {
        id: id.to_string(),
        name: name.to_string(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes,
        edges,
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    }
}

fn find_node_run<'a>(
    record: &'a WorkflowRunRecord,
    node_id: &str,
) -> &'a strmflow::models::WorkflowNodeRun {
    record
        .node_runs
        .iter()
        .find(|r| r.node_id == node_id)
        .unwrap_or_else(|| panic!("expected node run for '{}'", node_id))
}

fn node_run_index(record: &WorkflowRunRecord, node_id: &str) -> usize {
    record
        .node_runs
        .iter()
        .position(|r| r.node_id == node_id)
        .unwrap_or_else(|| panic!("expected node '{}' in ordered runs", node_id))
}

// ===========================================================================
// 1. OutboundPolicy & SSRF Security Boundaries
// ===========================================================================

#[test]
fn test_outbound_url_scheme_credential_control_char_and_malformed_rejection() {
    let policy = OutboundPolicy::default();

    let rejected = [
        "",
        "   ",
        "not-a-url",
        "example.com/hook",
        "file:///etc/passwd",
        "FILE:///etc/hosts",
        "gopher://127.0.0.1:6379/_INFO",
        "ftp://example.com/resource",
        "ftps://example.com/resource",
        "javascript:alert(1)",
        "data:text/plain;base64,SGVsbG8=",
        "ws://example.com/socket",
        "wss://example.com/socket",
        "dict://127.0.0.1:11211/stat",
        "http://",
        "https://",
        "http:///missing-host",
        "https://\\backslash-host",
        "http://user:pass@example.com/hook",
        "https://admin@example.com/hook",
        "http://:secret@example.com/hook",
        "http://example.com:99999/invalid-port",
        "http://example.com\n/injected",
        "http://example.com\r/injected",
        "http://example.com\0/null",
        "http://example.com\t/tab",
    ];

    for bad in rejected {
        assert!(
            policy.validate_url(bad).is_err(),
            "expected malformed or disallowed URL to be rejected: {:?}",
            bad
        );
    }

    let accepted = [
        "http://example.com/webhook",
        "https://api.example.com:8443/v1/hook?token=abc",
        "HTTP://UPPER.EXAMPLE.COM:8080/path",
        "HTTPS://93.184.216.34:443/ping",
        "https://[2606:4700:4700::1111]:8443/dns-query",
        "  https://api.example.com/trimmed  ",
    ];

    for ok in accepted {
        assert!(
            policy.validate_url(ok).is_ok(),
            "expected valid public URL to be accepted: {:?}",
            ok
        );
    }
}

#[test]
fn test_outbound_ip_classification_and_unconditional_blocks() {
    let default_policy = OutboundPolicy::default();

    // Unconditionally blocked metadata hostnames, link-local, AWS IMDSv2, unspecified,
    // multicast, broadcast, documentation, and benchmarking ranges.
    let unconditionally_blocked_urls = [
        "http://metadata.google.internal/computeMetadata/v1/",
        "http://sub.metadata.google.internal/computeMetadata/v1/",
        "http://METADATA.GOOGLE.INTERNAL./computeMetadata/v1/",
        "http://metadata.goog/computeMetadata/v1/",
        "http://foo.metadata.goog/",
        "http://metadata.azure.internal/metadata/instance",
        "http://metadata.aws.internal/latest/meta-data/",
        "http://169.254.169.254/latest/meta-data/",
        "http://169.254.0.1/",
        "http://169.254.255.254/",
        "http://[fe80::1]/",
        "http://[febf::1234]/",
        "http://[fd00:ec2::254]/latest/meta-data/",
        "http://0.0.0.0:8080/",
        "http://0.1.2.3/",
        "http://[::]:8096/",
        "http://224.0.0.1/",
        "http://239.255.255.250:1900/",
        "http://[ff02::1]/",
        "http://240.0.0.1/",
        "http://255.255.255.255/",
        "http://192.0.0.1/",
        "http://192.0.2.1/",
        "http://198.18.0.1/",
        "http://198.19.255.254/",
        "http://198.51.100.1/",
        "http://203.0.113.1/",
        "http://[2001:db8::1]/",
        // IPv4-mapped IPv6 bypass attempts
        "http://[::ffff:169.254.169.254]/latest/meta-data/",
        "http://[::ffff:0.0.0.0]:8080/",
        "http://[::ffff:224.0.0.1]/",
        "http://[::ffff:255.255.255.255]/",
    ];

    for url in unconditionally_blocked_urls {
        assert!(
            default_policy.validate_url(url).is_err(),
            "expected URL to be unconditionally blocked: {}",
            url
        );
    }

    // Deprecated IPv4-compatible IPv6 for metadata (::169.254.169.254) must also be blocked.
    let compat_imds: IpAddr = "::169.254.169.254".parse().unwrap();
    assert!(default_policy.check_ip(compat_imds, None).is_err());

    // Public boundary IPs immediately adjacent to private/CGNAT ranges must be allowed.
    let strict_policy = OutboundPolicy::from_options(true, &[]);
    let public_boundaries = [
        "1.1.1.1",
        "8.8.8.8",
        "9.255.255.254",
        "11.0.0.1",
        "100.63.255.254",
        "100.128.0.1",
        "172.15.255.254",
        "172.32.0.1",
        "192.167.255.254",
        "192.169.0.1",
        "2606:4700:4700::1111",
    ];
    for ip_str in public_boundaries {
        let ip: IpAddr = ip_str.parse().unwrap();
        assert!(
            strict_policy.check_ip(ip, None).is_ok(),
            "expected public boundary IP {} to be allowed even in strict mode",
            ip_str
        );
    }

    // Default self-hosted mode permits LAN / Docker / CGNAT / loopback / ULA.
    let self_hosted_allowed = [
        "http://127.0.0.1:5572/rc/noop",
        "http://[::1]:8096/emby",
        "http://10.0.0.5:8096/",
        "http://172.16.0.2:5244/",
        "http://172.31.255.254:5244/",
        "http://192.168.1.100:8096/",
        "http://100.64.0.1:8096/",
        "http://100.127.255.254:8096/",
        "http://[fc00::1]:8096/",
        "http://[fd12:3456:789a::1]:8096/",
    ];
    for url in self_hosted_allowed {
        assert!(
            default_policy.validate_url(url).is_ok(),
            "expected self-hosted URL to be allowed in default mode: {}",
            url
        );
    }
}

#[test]
fn test_outbound_strict_mode_and_allowlist_override_boundaries() {
    let strict_empty = OutboundPolicy::from_options(true, &[]);

    let blocked_in_strict = [
        "http://127.0.0.1:5572/rc/noop",
        "http://127.255.255.254:8080/",
        "http://2130706433/decimal-loopback",
        "http://0x7f000001/hex-loopback",
        "http://[::1]:8096/",
        "http://[::ffff:127.0.0.1]:8096/",
        "http://10.0.0.1:8096/",
        "http://172.16.0.1:8096/",
        "http://172.31.255.254:8096/",
        "http://192.168.1.100:5244/",
        "http://100.64.0.1:8096/",
        "http://100.127.255.254:8096/",
        "http://[fc00::1]:8096/",
        "http://[fd12:3456:789a::1]:8096/",
        "http://[::ffff:192.168.1.10]:5244/",
    ];

    for url in blocked_in_strict {
        assert!(
            strict_empty.validate_url(url).is_err(),
            "expected private/loopback/CGNAT/ULA URL to be blocked in strict mode: {}",
            url
        );
    }

    // Multi-delimiter allowlist (comma, semicolon, newline) with CIDRs, exact IPs, bracketed IPv6,
    // exact hostnames, wildcard suffixes, plus dangerous /0 and invalid entries that must be ignored.
    let policy = OutboundPolicy::from_options(
        true,
        &[
            "192.168.10.0/24, 10.20.30.40; [fd12:3456::1]".to_string(),
            "fd00::/8\nemby.local\n*.lan\n.internal".to_string(),
            "0.0.0.0/0, ::/0, 192.168.1.0/33, fd00::/129, *, *.*.lan".to_string(),
            // Attempted overrides for unconditional blocks must never take effect
            "169.254.169.254, fd00:ec2::254, metadata.google.internal, 0.0.0.0".to_string(),
        ],
    );

    // Explicit allowlist matches succeed
    assert!(policy
        .validate_url("http://192.168.10.55:8096/emby")
        .is_ok());
    assert!(policy
        .validate_url("http://10.20.30.40:5572/rc/noop")
        .is_ok());
    assert!(policy.validate_url("http://[fd12:3456::1]:5244/").is_ok());
    assert!(policy.validate_url("http://[fd00::99]:8096/").is_ok());

    // Non-matching private IPs stay blocked (confirming /0 entries were ignored)
    assert!(policy.validate_url("http://192.168.11.55:8096/").is_err());
    assert!(policy.validate_url("http://10.20.30.41:5572/").is_err());
    assert!(policy.validate_url("http://127.0.0.1:8080/").is_err());
    assert!(policy.validate_url("http://[::1]:8080/").is_err());

    // Unconditional blocks remain blocked even when explicitly listed or covered by fd00::/8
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

    // Hostname allowlist authorizes private IPs for matching hosts/suffixes...
    assert!(policy
        .check_ip(
            IpAddr::V4(Ipv4Addr::new(192, 168, 99, 5)),
            Some("emby.local")
        )
        .is_ok());
    assert!(policy
        .check_ip(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9)), Some("media.lan"))
        .is_ok());
    assert!(policy
        .check_ip(
            IpAddr::V4(Ipv4Addr::new(172, 20, 0, 3)),
            Some("api.internal")
        )
        .is_ok());
    // Bare suffix "lan" or "internal" must NOT match "*.lan" / ".internal"
    assert!(policy
        .check_ip(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9)), Some("lan"))
        .is_err());
    assert!(policy
        .check_ip(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9)), Some("internal"))
        .is_err());
    // ...but hostname allowlist NEVER bypasses loopback or metadata checks
    assert!(policy
        .check_ip(IpAddr::V4(Ipv4Addr::LOCALHOST), Some("emby.local"))
        .is_err());
    assert!(policy
        .check_ip(
            IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
            Some("emby.local")
        )
        .is_err());

    // Exact `localhost` allowlist permits loopback for `localhost` only, not arbitrary hosts
    let localhost_policy = OutboundPolicy::from_options(true, &["localhost".to_string()]);
    assert!(localhost_policy
        .check_ip(IpAddr::V4(Ipv4Addr::LOCALHOST), Some("localhost"))
        .is_ok());
    assert!(localhost_policy
        .check_ip(IpAddr::V6(Ipv6Addr::LOCALHOST), Some("LOCALHOST."))
        .is_ok());
    assert!(localhost_policy
        .check_ip(IpAddr::V4(Ipv4Addr::LOCALHOST), Some("evil.localhost"))
        .is_err());
}

#[test]
fn test_outbound_proxy_url_validation_and_truncate_body_for_log() {
    let default_policy = OutboundPolicy::default();

    for ok in [
        "http://127.0.0.1:7890",
        "http://user:pass@127.0.0.1:7890",
        "https://proxy.example.com:8443",
        "socks5://192.168.1.50:1080",
        "socks5h://user:pass@proxy.internal:1080",
        "SOCKS5://[::1]:1080",
    ] {
        assert!(
            default_policy.validate_proxy_url(ok).is_ok(),
            "expected proxy URL to be allowed in default mode: {}",
            ok
        );
    }

    for bad in [
        "",
        "   ",
        "ftp://proxy.example.com:21",
        "file:///etc/passwd",
        "gopher://127.0.0.1:6379/_INFO",
        "http:///no-host",
        "socks5:///no-host",
        "http://proxy.example.com\n:7890",
        "http://169.254.169.254:80",
        "socks5://169.254.169.254:1080",
        "socks5h://2852039166:1080", // decimal 169.254.169.254
        "http://[::ffff:169.254.169.254]:80",
        "http://[fd00:ec2::254]:80",
        "socks5h://metadata.google.internal:80",
        "http://0.0.0.0:7890",
    ] {
        assert!(
            default_policy.validate_proxy_url(bad).is_err(),
            "expected proxy URL to be rejected: {}",
            bad
        );
    }

    // Strict mode blocks loopback, localhost, and private proxies unless allowlisted
    let strict_policy = OutboundPolicy::from_options(true, &[]);
    for blocked in [
        "http://127.0.0.1:7890",
        "socks5://2130706433:1080",
        "http://localhost:7890",
        "http://sub.localhost:7890",
        "socks5://10.0.0.2:1080",
        "socks5h://192.168.1.10:1080",
    ] {
        assert!(
            strict_policy.validate_proxy_url(blocked).is_err(),
            "expected proxy URL to be blocked in strict mode: {}",
            blocked
        );
    }

    // Log body truncation normalizes newlines and preserves UTF-8 char boundaries
    assert_eq!(truncate_body_for_log("line1\r\nline2", 50), "line1  line2");
    assert_eq!(truncate_body_for_log("abcdef", 4), "abcd...(truncated)");
    assert_eq!(
        truncate_body_for_log("你好世界测试", 4),
        "你好世界...(truncated)"
    );
}

#[tokio::test]
async fn test_outbound_redirect_policy_blocks_ssrf_hops_and_enforces_max_hops() {
    let app = Router::new()
        .route("/ok", get(|| async { (StatusCode::OK, "reached-ok") }))
        .route(
            "/to-imds",
            get(|| async {
                (
                    StatusCode::FOUND,
                    [(header::LOCATION, "http://169.254.169.254/latest/meta-data/")],
                )
            }),
        )
        .route(
            "/to-metadata-host",
            get(|| async {
                (
                    StatusCode::FOUND,
                    [(
                        header::LOCATION,
                        "http://metadata.google.internal/computeMetadata/v1/",
                    )],
                )
            }),
        )
        .route(
            "/to-private",
            get(|| async {
                (
                    StatusCode::FOUND,
                    [(header::LOCATION, "http://10.0.0.1/internal")],
                )
            }),
        )
        .route(
            "/to-file",
            get(|| async {
                (
                    StatusCode::FOUND,
                    [(header::LOCATION, "file:///etc/passwd")],
                )
            }),
        )
        .route(
            "/hop/:n",
            get(|AxumPath(n): AxumPath<usize>| async move {
                if n == 0 {
                    (StatusCode::OK, "done").into_response()
                } else {
                    (
                        StatusCode::FOUND,
                        [(header::LOCATION, format!("/hop/{}", n - 1))],
                    )
                        .into_response()
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = common::AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    let base = format!("http://{}", addr);

    let policy = Arc::new(RwLock::new(OutboundPolicy::default()));
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(build_redirect_policy(policy.clone()))
        .build()
        .unwrap();

    // 1. Redirect to cloud metadata IP is blocked before any connection attempt
    let err_imds = client
        .get(format!("{}/to-imds", base))
        .send()
        .await
        .unwrap_err();
    assert!(
        err_imds.is_redirect() || err_imds.to_string().contains("禁止访问"),
        "expected redirect to IMDS to be blocked, got: {}",
        err_imds
    );

    // 2. Redirect to cloud metadata hostname is blocked before any DNS lookup
    let err_meta_host = client
        .get(format!("{}/to-metadata-host", base))
        .send()
        .await
        .unwrap_err();
    assert!(
        err_meta_host.is_redirect() || err_meta_host.to_string().contains("禁止访问"),
        "expected redirect to metadata.google.internal to be blocked, got: {}",
        err_meta_host
    );

    // 3. Redirect to disallowed scheme (file://) is never followed
    match client.get(format!("{}/to-file", base)).send().await {
        Err(err_file) => {
            assert!(
                err_file.is_redirect() || err_file.to_string().contains("协议"),
                "expected redirect to file:// to be blocked, got: {}",
                err_file
            );
        }
        Ok(resp) => {
            assert_eq!(resp.status(), StatusCode::FOUND);
            assert_eq!(resp.url().scheme(), "http");
        }
    }

    // 4. Strict-mode policy blocks redirect hop to non-allowlisted private IP (10.0.0.1)
    let strict_redirect_policy = Arc::new(RwLock::new(OutboundPolicy::from_options(
        true,
        &["127.0.0.1".to_string()],
    )));
    let strict_client = reqwest::Client::builder()
        .no_proxy()
        .redirect(build_redirect_policy(strict_redirect_policy))
        .build()
        .unwrap();
    let err_private = strict_client
        .get(format!("{}/to-private", base))
        .send()
        .await
        .unwrap_err();
    assert!(
        err_private.is_redirect() || err_private.to_string().contains("禁止访问"),
        "expected redirect to private IP in strict mode to be blocked, got: {}",
        err_private
    );

    // 5. Redirect chain below MAX_REDIRECT_HOPS succeeds
    let ok_hops = client
        .get(format!("{}/hop/{}", base, MAX_REDIRECT_HOPS - 1))
        .send()
        .await
        .expect("redirect chain below MAX_REDIRECT_HOPS should succeed");
    assert_eq!(ok_hops.status(), StatusCode::OK);
    assert_eq!(ok_hops.text().await.unwrap(), "done");

    // 6. Redirect chain reaching MAX_REDIRECT_HOPS is rejected
    let too_many_hops = client
        .get(format!("{}/hop/{}", base, MAX_REDIRECT_HOPS))
        .send()
        .await
        .unwrap_err();
    assert!(
        too_many_hops.is_redirect() || too_many_hops.to_string().contains("重定向次数超过上限"),
        "expected redirect chain reaching MAX_REDIRECT_HOPS to fail, got: {}",
        too_many_hops
    );

    // 5. IntegrationDispatcher runtime policy updates enforce strict mode & allowlist dynamically
    let dispatcher = IntegrationDispatcher::new_with_policy(true, &[]).unwrap();
    assert!(dispatcher
        .validate_outbound_url(&format!("{}/ok", base))
        .is_err());
    assert!(dispatcher
        .send_workflow_http_request("GET", &format!("{}/ok", base), &[], None)
        .await
        .is_err());

    dispatcher.update_outbound_policy(true, &["127.0.0.1".to_string()]);
    assert!(dispatcher
        .validate_outbound_url(&format!("{}/ok", base))
        .is_ok());
    let (status, body) = dispatcher
        .send_workflow_http_request("GET", &format!("{}/ok", base), &[], None)
        .await
        .expect("allowlisted loopback request should succeed");
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "reached-ok");

    server.abort();
}

// ===========================================================================
// 2. Workflow DAG Validation & Execution
// ===========================================================================

#[test]
fn test_workflow_dag_validation_cycles_missing_refs_duplicates_and_cron_nodes() {
    let delay_cfg = json!({ "seconds": 0 });

    // Valid diamond DAG passes
    let valid_diamond = make_workflow(
        "wf_valid",
        "ValidDiamond",
        vec![
            make_node("t", "trigger_manual", json!({}), WorkflowErrorPolicy::Stop),
            make_node("a", "delay", delay_cfg.clone(), WorkflowErrorPolicy::Stop),
            make_node("b", "delay", delay_cfg.clone(), WorkflowErrorPolicy::Stop),
            make_node("m", "merge", json!({}), WorkflowErrorPolicy::Stop),
        ],
        vec![
            make_edge("e1", "t", "out", "a"),
            make_edge("e2", "t", "out", "b"),
            make_edge("e3", "a", "out", "m"),
            make_edge("e4", "b", "out", "m"),
        ],
    );
    assert!(validate_workflow_dag(&valid_diamond).is_ok());

    // Self-loop rejected
    let self_loop = make_workflow(
        "wf_self",
        "SelfLoop",
        vec![make_node(
            "a",
            "delay",
            delay_cfg.clone(),
            WorkflowErrorPolicy::Stop,
        )],
        vec![make_edge("e1", "a", "out", "a")],
    );
    assert!(validate_workflow_dag(&self_loop).is_err());

    // 2-node cycle rejected
    let two_cycle = make_workflow(
        "wf_2cyc",
        "TwoCycle",
        vec![
            make_node("a", "delay", delay_cfg.clone(), WorkflowErrorPolicy::Stop),
            make_node("b", "delay", delay_cfg.clone(), WorkflowErrorPolicy::Stop),
        ],
        vec![
            make_edge("e1", "a", "out", "b"),
            make_edge("e2", "b", "out", "a"),
        ],
    );
    assert!(validate_workflow_dag(&two_cycle).is_err());

    // 3-node cycle rejected
    let three_cycle = make_workflow(
        "wf_3cyc",
        "ThreeCycle",
        vec![
            make_node("a", "delay", delay_cfg.clone(), WorkflowErrorPolicy::Stop),
            make_node("b", "delay", delay_cfg.clone(), WorkflowErrorPolicy::Stop),
            make_node("c", "delay", delay_cfg.clone(), WorkflowErrorPolicy::Stop),
        ],
        vec![
            make_edge("e1", "a", "out", "b"),
            make_edge("e2", "b", "out", "c"),
            make_edge("e3", "c", "out", "a"),
        ],
    );
    assert!(validate_workflow_dag(&three_cycle).is_err());

    // Missing source node reference rejected
    let missing_src = make_workflow(
        "wf_msrc",
        "MissingSrc",
        vec![make_node(
            "b",
            "delay",
            delay_cfg.clone(),
            WorkflowErrorPolicy::Stop,
        )],
        vec![make_edge("e1", "ghost", "out", "b")],
    );
    assert!(validate_workflow_dag(&missing_src).is_err());

    // Missing target node reference rejected
    let missing_dst = make_workflow(
        "wf_mdst",
        "MissingDst",
        vec![make_node(
            "a",
            "delay",
            delay_cfg.clone(),
            WorkflowErrorPolicy::Stop,
        )],
        vec![make_edge("e1", "a", "out", "ghost")],
    );
    assert!(validate_workflow_dag(&missing_dst).is_err());

    // Empty / whitespace node ID rejected
    let empty_id = make_workflow(
        "wf_empty_id",
        "EmptyId",
        vec![make_node(
            "   ",
            "delay",
            delay_cfg.clone(),
            WorkflowErrorPolicy::Stop,
        )],
        vec![],
    );
    assert!(validate_workflow_dag(&empty_id).is_err());

    // Duplicate node ID rejected
    let dup_id = make_workflow(
        "wf_dup_id",
        "DupId",
        vec![
            make_node(
                "same",
                "delay",
                delay_cfg.clone(),
                WorkflowErrorPolicy::Stop,
            ),
            make_node("same", "delay", delay_cfg, WorkflowErrorPolicy::Stop),
        ],
        vec![],
    );
    assert!(validate_workflow_dag(&dup_id).is_err());

    // trigger_cron with invalid cron expression rejected; valid or empty cron passes
    let bad_cron_wf = make_workflow(
        "wf_bad_cron",
        "BadCron",
        vec![make_node(
            "c1",
            "trigger_cron",
            json!({ "cron": "99 * * * *" }),
            WorkflowErrorPolicy::Stop,
        )],
        vec![],
    );
    assert!(validate_workflow_dag(&bad_cron_wf).is_err());

    let good_cron_wf = make_workflow(
        "wf_good_cron",
        "GoodCron",
        vec![
            make_node(
                "c1",
                "trigger_cron",
                json!({ "cron": "*/15 0-6 * * 1-5" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "c2",
                "trigger_cron",
                json!({ "cron": "" }),
                WorkflowErrorPolicy::Stop,
            ),
        ],
        vec![],
    );
    assert!(validate_workflow_dag(&good_cron_wf).is_ok());
}

#[tokio::test]
async fn test_workflow_execution_topological_ordering_and_diamond_merge() {
    let h = TestHarness::new().await;

    let wf = make_workflow(
        "wf_topo_diamond",
        "DiamondTopo",
        vec![
            make_node(
                "start",
                "trigger_manual",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "left",
                "delay",
                json!({ "seconds": 0 }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "right",
                "delay",
                json!({ "seconds": 0 }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node("join", "merge", json!({}), WorkflowErrorPolicy::Stop),
            make_node(
                "done",
                "notify_message",
                json!({ "title": "Done {{workflow_name}}" }),
                WorkflowErrorPolicy::Stop,
            ),
        ],
        vec![
            make_edge("e1", "start", "out", "left"),
            make_edge("e2", "start", "out", "right"),
            make_edge("e3", "left", "out", "join"),
            make_edge("e4", "right", "out", "join"),
            make_edge("e5", "join", "out", "done"),
        ],
    );
    h.db.upsert_workflow(&wf).await.unwrap();

    let rec = execute_workflow(&h.coord, &wf, "Manual", vec![], json!({}))
        .await
        .expect("diamond DAG should execute cleanly");

    assert_eq!(rec.status, "success");
    assert_eq!(rec.node_runs.len(), 5);
    for nr in &rec.node_runs {
        assert_eq!(nr.status, "success", "node '{}' should succeed", nr.node_id);
    }

    // Topological ordering invariants
    let idx_start = node_run_index(&rec, "start");
    let idx_left = node_run_index(&rec, "left");
    let idx_right = node_run_index(&rec, "right");
    let idx_join = node_run_index(&rec, "join");
    let idx_done = node_run_index(&rec, "done");

    assert!(idx_start < idx_left && idx_start < idx_right);
    assert!(idx_left < idx_join && idx_right < idx_join);
    assert!(idx_join < idx_done);

    // Run record persisted to SQLite
    let persisted =
        h.db.list_workflow_runs("wf_topo_diamond", 10)
            .await
            .unwrap();
    assert_eq!(persisted.len(), 1);
    assert_eq!(persisted[0].id, rec.id);
    assert_eq!(persisted[0].status, "success");
}

#[tokio::test]
async fn test_workflow_conditional_branching_and_unreachable_skipping() {
    let h = TestHarness::new().await;

    let build_branch_wf = |id: &str, cond_cfg: Value| {
        make_workflow(
            id,
            "BranchWF",
            vec![
                make_node(
                    "trig",
                    "trigger_manual",
                    json!({}),
                    WorkflowErrorPolicy::Stop,
                ),
                make_node("cond", "condition", cond_cfg, WorkflowErrorPolicy::Stop),
                make_node(
                    "true_step",
                    "delay",
                    json!({ "seconds": 0 }),
                    WorkflowErrorPolicy::Stop,
                ),
                make_node(
                    "true_leaf",
                    "delay",
                    json!({ "seconds": 0 }),
                    WorkflowErrorPolicy::Stop,
                ),
                make_node(
                    "false_step",
                    "delay",
                    json!({ "seconds": 0 }),
                    WorkflowErrorPolicy::Stop,
                ),
                make_node(
                    "orphan",
                    "delay",
                    json!({ "seconds": 0 }),
                    WorkflowErrorPolicy::Stop,
                ),
            ],
            vec![
                make_edge("e1", "trig", "out", "cond"),
                make_edge("e2", "cond", "true", "true_step"),
                make_edge("e3", "true_step", "out", "true_leaf"),
                make_edge("e4", "cond", "false", "false_step"),
            ],
        )
    };

    // 1. payload_contains matches case-insensitively -> takes `true` branch, skips `false` & `orphan`
    let wf_true = build_branch_wf(
        "wf_branch_true",
        json!({ "rule": "payload_contains", "keyword": "4k_hdr" }),
    );
    let rec_true = execute_workflow(
        &h.coord,
        &wf_true,
        "Webhook",
        vec!["trig".to_string()],
        json!({ "category": "Movies_4K_HDR" }),
    )
    .await
    .unwrap();

    assert_eq!(rec_true.status, "success");
    assert_eq!(
        find_node_run(&rec_true, "cond").branch_taken.as_deref(),
        Some("true")
    );
    assert_eq!(find_node_run(&rec_true, "true_step").status, "success");
    assert_eq!(find_node_run(&rec_true, "true_leaf").status, "success");
    assert_eq!(find_node_run(&rec_true, "false_step").status, "skipped");
    assert_eq!(find_node_run(&rec_true, "orphan").status, "skipped");

    // 2. payload_contains miss -> takes `false` branch, skips entire `true` subtree
    let rec_false = execute_workflow(
        &h.coord,
        &wf_true,
        "Webhook",
        vec!["trig".to_string()],
        json!({ "category": "1080p_SDR" }),
    )
    .await
    .unwrap();

    assert_eq!(rec_false.status, "success");
    assert_eq!(
        find_node_run(&rec_false, "cond").branch_taken.as_deref(),
        Some("false")
    );
    assert_eq!(find_node_run(&rec_false, "false_step").status, "success");
    assert_eq!(find_node_run(&rec_false, "true_step").status, "skipped");
    assert_eq!(find_node_run(&rec_false, "true_leaf").status, "skipped");

    // 3. Unknown condition rule evaluates to `false` safely without failing the node
    let wf_unknown_rule = build_branch_wf(
        "wf_branch_unknown",
        json!({ "rule": "nonexistent_rule_xyz" }),
    );
    let rec_unknown = execute_workflow(
        &h.coord,
        &wf_unknown_rule,
        "Manual",
        vec!["trig".to_string()],
        json!({}),
    )
    .await
    .unwrap();
    assert_eq!(rec_unknown.status, "success");
    assert_eq!(
        find_node_run(&rec_unknown, "cond").branch_taken.as_deref(),
        Some("false")
    );
    assert_eq!(find_node_run(&rec_unknown, "false_step").status, "success");
    assert_eq!(find_node_run(&rec_unknown, "true_step").status, "skipped");
}

#[tokio::test]
async fn test_workflow_error_propagation_stop_vs_continue_and_ssrf_http_node() {
    let h = TestHarness::new().await;

    // 1. SSRF-blocked http_request node with Stop policy halts downstream and records error
    let wf_ssrf_stop = make_workflow(
        "wf_ssrf_stop",
        "SsrfStop",
        vec![
            make_node(
                "trig",
                "trigger_manual",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "ssrf_req",
                "http_request",
                json!({
                    "method": "GET",
                    "url": "http://169.254.169.254/latest/meta-data/"
                }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "after",
                "delay",
                json!({ "seconds": 0 }),
                WorkflowErrorPolicy::Stop,
            ),
        ],
        vec![
            make_edge("e1", "trig", "out", "ssrf_req"),
            make_edge("e2", "ssrf_req", "out", "after"),
        ],
    );

    let stop_rec = execute_workflow(&h.coord, &wf_ssrf_stop, "Manual", vec![], json!({}))
        .await
        .unwrap();
    assert_eq!(stop_rec.status, "partial");
    let ssrf_run = find_node_run(&stop_rec, "ssrf_req");
    assert_eq!(ssrf_run.status, "failed");
    assert!(
        ssrf_run.error.as_deref().unwrap_or("").contains("禁止访问"),
        "expected SSRF block message, got: {:?}",
        ssrf_run.error
    );
    assert_eq!(find_node_run(&stop_rec, "after").status, "skipped");

    // 2. Continue policy propagates failure state (`ctx.ok == false`) to downstream `prev_errors_empty`
    let wf_continue_cond = make_workflow(
        "wf_continue_cond",
        "ContinueCond",
        vec![
            make_node(
                "trig",
                "trigger_manual",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "bad_kind",
                "unsupported_custom_node",
                json!({}),
                WorkflowErrorPolicy::Continue,
            ),
            make_node(
                "check_ok",
                "condition",
                json!({ "rule": "prev_errors_empty" }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "on_ok",
                "delay",
                json!({ "seconds": 0 }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "on_err",
                "delay",
                json!({ "seconds": 0 }),
                WorkflowErrorPolicy::Stop,
            ),
        ],
        vec![
            make_edge("e1", "trig", "out", "bad_kind"),
            make_edge("e2", "bad_kind", "out", "check_ok"),
            make_edge("e3", "check_ok", "true", "on_ok"),
            make_edge("e4", "check_ok", "false", "on_err"),
        ],
    );

    let cont_rec = execute_workflow(&h.coord, &wf_continue_cond, "Manual", vec![], json!({}))
        .await
        .unwrap();
    assert_eq!(cont_rec.status, "partial");
    assert_eq!(find_node_run(&cont_rec, "bad_kind").status, "failed");
    assert_eq!(
        find_node_run(&cont_rec, "check_ok").branch_taken.as_deref(),
        Some("false")
    );
    assert_eq!(find_node_run(&cont_rec, "on_ok").status, "skipped");
    assert_eq!(find_node_run(&cont_rec, "on_err").status, "success");

    // 3. Workflow where the only executed node fails reports overall status "failed"
    let wf_all_fail = make_workflow(
        "wf_all_fail",
        "AllFail",
        vec![make_node(
            "only_fail",
            "http_request",
            json!({ "url": "" }),
            WorkflowErrorPolicy::Stop,
        )],
        vec![],
    );
    let fail_rec = execute_workflow(&h.coord, &wf_all_fail, "Manual", vec![], json!({}))
        .await
        .unwrap();
    assert_eq!(fail_rec.status, "failed");
    assert_eq!(find_node_run(&fail_rec, "only_fail").status, "failed");
}

#[tokio::test]
async fn test_workflow_template_variable_interpolation_and_edge_cases() {
    let h = TestHarness::new().await;

    // Local loopback HTTP sink to capture rendered http_request bodies with zero external network
    let captured_bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let app = Router::new()
        .route(
            "/capture",
            post(
                |State(store): State<Arc<Mutex<Vec<String>>>>, body: String| async move {
                    store.lock().push(body);
                    (StatusCode::OK, "ok")
                },
            ),
        )
        .with_state(captured_bodies.clone());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = common::AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    let capture_url = format!("http://{}/capture", addr);

    // 1. Full template placeholders with non-empty upstream summaries + JSON payload + unknown token
    let wf_full = make_workflow(
        "wf_tpl_full",
        "媒体同步-α",
        vec![
            make_node(
                "trig",
                "trigger_manual",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "step_a",
                "delay",
                json!({ "seconds": 0 }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "step_b",
                "delay",
                json!({ "seconds": 0 }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "hook",
                "http_request",
                json!({
                    "method": "POST",
                    "url": capture_url,
                    "body": "wf={{workflow_name}}|src={{trigger_source}}|sum={{summary}}|c={{strm_created}}|d={{strm_deleted}}|ch={{changed_count}}|dup={{dedupe_found}}|pl={{payload}}|keep={{unknown_var}}"
                }),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "note",
                "notify_message",
                json!({
                    "title": "[{{trigger_source}}] {{workflow_name}} ({{changed_count}})"
                }),
                WorkflowErrorPolicy::Stop,
            ),
        ],
        vec![
            make_edge("e1", "trig", "out", "step_a"),
            make_edge("e2", "trig", "out", "step_b"),
            make_edge("e3", "step_a", "out", "hook"),
            make_edge("e4", "step_b", "out", "hook"),
            make_edge("e5", "hook", "out", "note"),
        ],
    );

    let rec_full = execute_workflow(
        &h.coord,
        &wf_full,
        "Webhook",
        vec![],
        json!({ "library": "4K Movies", "count": 2 }),
    )
    .await
    .unwrap();
    assert_eq!(rec_full.status, "success");

    let note_run = find_node_run(&rec_full, "note");
    assert!(
        note_run.summary.contains("[Webhook] 媒体同步-α (0)"),
        "expected interpolated notify title in summary, got: {}",
        note_run.summary
    );

    let bodies = captured_bodies.lock().clone();
    assert_eq!(bodies.len(), 1);
    let rendered = &bodies[0];
    assert!(rendered.contains("wf=媒体同步-α"));
    assert!(rendered.contains("src=Webhook"));
    assert!(rendered.contains("c=0|d=0|ch=0|dup=0"));
    assert!(rendered.contains("pl={\"count\":2,\"library\":\"4K Movies\"}"));
    assert!(rendered.contains("keep={{unknown_var}}"));
    // Both upstream delay summaries joined by '；'
    assert!(rendered.contains("Label-step_a: 已等待 0 秒"));
    assert!(rendered.contains("Label-step_b: 已等待 0 秒"));
    assert!(rendered.contains("；"));

    // 2. Edge case: Value::Null payload renders `{{payload}}` as empty and trigger-only upstream
    //    uses default summary `"上游已完成"`.
    let wf_null = make_workflow(
        "wf_tpl_null",
        "NullEdge",
        vec![
            make_node(
                "trig",
                "trigger_manual",
                json!({}),
                WorkflowErrorPolicy::Stop,
            ),
            make_node(
                "hook",
                "http_request",
                json!({
                    "method": "POST",
                    "url": capture_url,
                    "body": "sum={{summary}}|pl={{payload}}"
                }),
                WorkflowErrorPolicy::Stop,
            ),
        ],
        vec![make_edge("e1", "trig", "out", "hook")],
    );

    let rec_null = execute_workflow(&h.coord, &wf_null, "Manual", vec![], Value::Null)
        .await
        .unwrap();
    assert_eq!(rec_null.status, "success");

    let bodies_after = captured_bodies.lock().clone();
    assert_eq!(bodies_after.len(), 2);
    assert_eq!(bodies_after[1], "sum=上游已完成|pl=");

    server.abort();
}

// ===========================================================================
// 3. Workflow Cron Scheduling
// ===========================================================================

#[test]
fn test_cron_expression_validation_and_syntax_rejection() {
    let valid_exprs = [
        "* * * * *",
        "0 0 1 1 0",
        "59 23 31 12 6",
        "0 0 * * 7",
        "*/15 0-6 * * 1-5",
        "5/10 1,5,9,23 1-15/2 1-12/3 0,6",
        "10-50/10 * * * *",
        "  0   3   *   *   *  ",
        "0 12 * * 5-7",
    ];
    for expr in valid_exprs {
        assert!(
            validate_cron_expr(expr).is_ok(),
            "expected valid cron expression to pass: {:?}",
            expr
        );
    }

    let invalid_exprs = [
        "",
        "   ",
        "* * * *",
        "* * * * * *",
        "60 * * * *",
        "* 24 * * *",
        "* * 0 * *",
        "* * 32 * *",
        "* * * 0 *",
        "* * * 13 *",
        "* * * * 8",
        "*/0 * * * *",
        "1-5/0 * * * *",
        "*/abc * * * *",
        "10-5 * * * *",
        "* 20-10 * * *",
        "1,,2 * * * *",
        ",5 * * * *",
        "5, * * * *",
        "abc * * * *",
        "1-abc * * * *",
        "abc-5 * * * *",
    ];
    for expr in invalid_exprs {
        assert!(
            validate_cron_expr(expr).is_err(),
            "expected invalid cron expression to be rejected: {:?}",
            expr
        );
    }
}

#[test]
fn test_cron_boundary_matching_and_dow_normalization() {
    let local_dt = |y: i32, m: u32, d: u32, hh: u32, mm: u32| {
        Local
            .with_ymd_and_hms(y, m, d, hh, mm, 0)
            .earliest()
            .expect("valid local datetime")
    };

    // Midnight on New Year's Day (2026-01-01 is Thursday, dow=4)
    let jan1_midnight = local_dt(2026, 1, 1, 0, 0);
    assert!(cron_matches_local("0 0 1 1 *", &jan1_midnight).unwrap());
    assert!(cron_matches_local("0 0 1 1 4", &jan1_midnight).unwrap());
    assert!(!cron_matches_local("0 0 1 1 5", &jan1_midnight).unwrap());
    assert!(!cron_matches_local("1 0 1 1 *", &jan1_midnight).unwrap());

    // Last minute of the year (2026-12-31 is Thursday, dow=4)
    let dec31_last_min = local_dt(2026, 12, 31, 23, 59);
    assert!(cron_matches_local("59 23 31 12 *", &dec31_last_min).unwrap());
    assert!(!cron_matches_local("58 23 31 12 *", &dec31_last_min).unwrap());

    // Leap day (2024-02-29 is Thursday, dow=4)
    let leap_day = local_dt(2024, 2, 29, 12, 30);
    assert!(cron_matches_local("30 12 29 2 *", &leap_day).unwrap());
    assert!(!cron_matches_local("30 12 28 2 *", &leap_day).unwrap());

    // Step alignment (`*/15` and `5/20`)
    for mm in [0, 15, 30, 45] {
        let dt = local_dt(2026, 6, 15, 10, mm);
        assert!(cron_matches_local("*/15 10 * * *", &dt).unwrap());
    }
    for mm in [1, 14, 16, 59] {
        let dt = local_dt(2026, 6, 15, 10, mm);
        assert!(!cron_matches_local("*/15 10 * * *", &dt).unwrap());
    }
    for mm in [5, 25, 45] {
        let dt = local_dt(2026, 6, 15, 10, mm);
        assert!(cron_matches_local("5/20 10 * * *", &dt).unwrap());
    }
    for mm in [0, 20, 40] {
        let dt = local_dt(2026, 6, 15, 10, mm);
        assert!(!cron_matches_local("5/20 10 * * *", &dt).unwrap());
    }

    // Sunday DOW normalization: both 0 and 7 match Sunday (2026-12-06 is Sunday)
    let sunday = local_dt(2026, 12, 6, 3, 0);
    assert!(cron_matches_local("0 3 * * 0", &sunday).unwrap());
    assert!(cron_matches_local("0 3 * * 7", &sunday).unwrap());
    assert!(!cron_matches_local("0 3 * * 1-5", &sunday).unwrap());

    // Weekday range 1-5 matches Monday (2026-12-07) and Friday (2026-12-11), rejects Saturday (2026-12-12)
    let monday = local_dt(2026, 12, 7, 9, 0);
    let friday = local_dt(2026, 12, 11, 9, 0);
    let saturday = local_dt(2026, 12, 12, 9, 0);
    assert!(cron_matches_local("0 9 * * 1-5", &monday).unwrap());
    assert!(cron_matches_local("0 9 * * 1-5", &friday).unwrap());
    assert!(!cron_matches_local("0 9 * * 1-5", &saturday).unwrap());

    // Invalid cron expression returns Err from cron_matches_local
    assert!(cron_matches_local("invalid cron", &sunday).is_err());
    assert!(cron_matches_local("*/0 * * * *", &sunday).is_err());
}

#[tokio::test]
async fn test_tick_cron_workflows_with_loaded_respects_enabled_dedup_and_shutdown() {
    let h = TestHarness::new().await;

    let enabled_wf = make_workflow(
        "wf_cron_enabled",
        "EnabledCron",
        vec![make_node(
            "c1",
            "trigger_cron",
            json!({ "cron": "* * * * *" }),
            WorkflowErrorPolicy::Stop,
        )],
        vec![],
    );
    let mut disabled_wf = make_workflow(
        "wf_cron_disabled",
        "DisabledCron",
        vec![make_node(
            "c2",
            "trigger_cron",
            json!({ "cron": "* * * * *" }),
            WorkflowErrorPolicy::Stop,
        )],
        vec![],
    );
    disabled_wf.enabled = false;

    h.db.upsert_workflow(&enabled_wf).await.unwrap();
    h.db.upsert_workflow(&disabled_wf).await.unwrap();

    // 1. Shutdown already active -> spawns nothing
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(true);
    let mut tasks = tokio::task::JoinSet::new();
    let mut fired_minutes = HashMap::new();
    tick_cron_workflows_with_loaded(
        &h.coord,
        vec![enabled_wf.clone(), disabled_wf.clone()],
        &mut fired_minutes,
        &shutdown_rx,
        &mut tasks,
    );
    assert_eq!(
        tasks.len(),
        0,
        "shutdown=true must suppress all cron spawns"
    );
    assert!(fired_minutes.is_empty());

    // 2. Shutdown inactive -> fires enabled workflow once, skips disabled workflow, and deduplicates
    shutdown_tx.send(false).unwrap();
    let pre_minute = Local::now().format("%Y-%m-%d %H:%M").to_string();
    tick_cron_workflows_with_loaded(
        &h.coord,
        vec![enabled_wf.clone(), disabled_wf.clone()],
        &mut fired_minutes,
        &shutdown_rx,
        &mut tasks,
    );
    let post_minute = Local::now().format("%Y-%m-%d %H:%M").to_string();
    assert_eq!(tasks.len(), 1, "only the enabled workflow should spawn");
    assert!(fired_minutes.contains_key("wf_cron_enabled:c1"));
    assert!(!fired_minutes.contains_key("wf_cron_disabled:c2"));

    // Calling again in the same minute must not spawn a duplicate task
    if pre_minute == post_minute {
        tick_cron_workflows_with_loaded(
            &h.coord,
            vec![enabled_wf.clone(), disabled_wf.clone()],
            &mut fired_minutes,
            &shutdown_rx,
            &mut tasks,
        );
        assert_eq!(
            tasks.len(),
            1,
            "second tick in the same minute must be deduplicated"
        );
    }

    while tasks.join_next().await.is_some() {}

    let enabled_runs =
        h.db.list_workflow_runs("wf_cron_enabled", 10)
            .await
            .unwrap();
    let disabled_runs =
        h.db.list_workflow_runs("wf_cron_disabled", 10)
            .await
            .unwrap();
    assert_eq!(enabled_runs.len(), 1);
    assert_eq!(enabled_runs[0].trigger_source, "CronSchedule");
    assert_eq!(disabled_runs.len(), 0);
}

#[test]
fn test_workflow_dag_additional_boundary_cases() {
    let delay_cfg = json!({ "seconds": 0 });

    // Empty workflow with zero nodes and zero edges is valid.
    let empty_wf = make_workflow("wf_empty", "Empty", vec![], vec![]);
    assert!(validate_workflow_dag(&empty_wf).is_ok());

    // Self-loop edge must be rejected with a clear error.
    let self_loop = make_workflow(
        "wf_self_loop",
        "SelfLoop",
        vec![make_node(
            "a",
            "delay",
            delay_cfg.clone(),
            WorkflowErrorPolicy::Stop,
        )],
        vec![make_edge("e_self", "a", "out", "a")],
    );
    let self_loop_err =
        validate_workflow_dag(&self_loop).expect_err("self-loop edge must be rejected");
    assert!(
        self_loop_err.to_string().contains("不能连线到自身"),
        "unexpected self-loop error: {}",
        self_loop_err
    );

    // Edge referencing a blank/missing node ID must be rejected.
    let blank_target = make_workflow(
        "wf_blank_edge",
        "BlankEdge",
        vec![make_node(
            "a",
            "delay",
            delay_cfg.clone(),
            WorkflowErrorPolicy::Stop,
        )],
        vec![make_edge("e_blank", "a", "out", "")],
    );
    assert!(validate_workflow_dag(&blank_target).is_err());

    // Multiple disconnected acyclic components are valid.
    let disconnected = make_workflow(
        "wf_disconnected",
        "Disconnected",
        vec![
            make_node("a1", "delay", delay_cfg.clone(), WorkflowErrorPolicy::Stop),
            make_node("a2", "delay", delay_cfg.clone(), WorkflowErrorPolicy::Stop),
            make_node("b1", "delay", delay_cfg.clone(), WorkflowErrorPolicy::Stop),
            make_node("b2", "delay", delay_cfg, WorkflowErrorPolicy::Stop),
        ],
        vec![
            make_edge("e_a", "a1", "out", "a2"),
            make_edge("e_b", "b1", "out", "b2"),
        ],
    );
    assert!(validate_workflow_dag(&disconnected).is_ok());
}

#[tokio::test]
async fn test_concurrent_workflow_executions_and_ipv6_mapped_strict_blocks() {
    // Strict outbound policy must reject IPv4-mapped IPv6 loopback/private/CGNAT addresses
    // as well as native IPv6 loopback and ULA ranges.
    let strict = OutboundPolicy::from_options(true, &[]);
    for blocked in [
        "http://[::ffff:127.0.0.1]:8080/",
        "http://[::ffff:10.0.0.1]/",
        "http://[::ffff:192.168.1.10]:8096/",
        "http://[::ffff:172.16.0.5]/",
        "http://[::ffff:100.64.0.1]:8080/",
        "http://[::1]:8080/",
        "http://[fc00::1]:8080/",
        "http://[fd12:3456::1]:8080/",
    ] {
        assert!(
            strict.validate_url(blocked).is_err(),
            "strict policy must block {}",
            blocked
        );
    }

    // Concurrent executions of distinct workflow definitions must complete with isolated runs.
    let h = TestHarness::new().await;
    let mut workflows = Vec::new();
    for idx in 0..4usize {
        let wf = make_workflow(
            &format!("wf_concurrent_runs_{}", idx),
            &format!("ConcurrentRuns_{}", idx),
            vec![
                make_node(
                    "trig",
                    "trigger_manual",
                    json!({}),
                    WorkflowErrorPolicy::Stop,
                ),
                make_node(
                    "d1",
                    "delay",
                    json!({ "seconds": 0 }),
                    WorkflowErrorPolicy::Stop,
                ),
            ],
            vec![make_edge("e1", "trig", "out", "d1")],
        );
        h.db.upsert_workflow(&wf).await.unwrap();
        workflows.push(wf);
    }

    let barrier = Arc::new(tokio::sync::Barrier::new(4));
    let mut handles = Vec::new();
    for (idx, wf_c) in workflows.into_iter().enumerate() {
        let coord = h.coord.clone();
        let bar = barrier.clone();
        handles.push(tokio::spawn(async move {
            bar.wait().await;
            execute_workflow(
                &coord,
                &wf_c,
                &format!("Concurrent#{}", idx),
                Vec::new(),
                json!({ "seq": idx }),
            )
            .await
        }));
    }

    let mut run_ids = std::collections::HashSet::new();
    for handle in handles {
        let run = handle
            .await
            .expect("workflow task should not panic")
            .expect("concurrent workflow run should succeed");
        assert_eq!(run.status, "success");
        assert!(
            run_ids.insert(run.id),
            "each concurrent execution must have a unique run id"
        );
    }
    assert_eq!(run_ids.len(), 4);

    for idx in 0..4usize {
        let persisted =
            h.db.list_workflow_runs(&format!("wf_concurrent_runs_{}", idx), 10)
                .await
                .expect("list concurrent workflow runs");
        assert_eq!(persisted.len(), 1);
    }
}

#[test]
fn test_outbound_url_obfuscated_loopback_metadata_and_scheme_boundaries() {
    let strict = OutboundPolicy::from_options(true, &[]);

    // Obfuscated loopback, unspecified bind, link-local cloud metadata, and non-HTTP schemes must be blocked.
    for blocked in [
        "http://2130706433/",
        "http://0x7f000001:8080/",
        "http://0.0.0.0:8686/",
        "http://[::]:8686/",
        "http://169.254.169.254/latest/meta-data/",
        "http://[fe80::1]/",
        "file:///etc/passwd",
        "ftp://example.com/file.mkv",
        "gopher://127.0.0.1:6379/_INFO",
        "http://user:pass@example.com/hook",
        "http://example.com/hook\r\nX-Injected: 1",
    ] {
        assert!(
            strict.validate_url(blocked).is_err(),
            "strict outbound policy must reject {:?}",
            blocked
        );
    }
}
