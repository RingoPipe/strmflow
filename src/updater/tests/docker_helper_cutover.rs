use super::super::*;
use super::fixtures::docker_mock::*;
use serde_json::json;
use std::sync::{Arc, Mutex};

#[tokio::test]
async fn test_helper_multi_network_staged_connect_order_and_cleanup() {
    let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stopped_clone = Arc::clone(&stopped);
    let server = MockDockerServer::start(Arc::new(move |req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/oldcid123456/json") => {
                let is_running = !stopped_clone.load(std::sync::atomic::Ordering::SeqCst);
                (
                    200,
                    serde_json::to_vec(&multi_network_inspect(is_running)).unwrap(),
                )
            }
            ("POST", "/containers/oldcid123456/stop?t=25") => {
                stopped_clone.store(true, std::sync::atomic::Ordering::SeqCst);
                (204, Vec::new())
            }
            ("POST", p)
                if p.starts_with("/containers/oldcid123456/rename?name=strmflow%2Drollback%2D") =>
            {
                (204, Vec::new())
            }
            ("POST", "/containers/create?name=strmflow") => (
                201,
                serde_json::to_vec(&json!({ "Id": "newcid999999" })).unwrap(),
            ),
            ("POST", "/networks/alpha%5Fnet/connect")
            | ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
            ("POST", "/containers/newcid999999/start") => (204, Vec::new()),
            ("GET", "/containers/newcid999999/json") => (
                200,
                serde_json::to_vec(&json!({
                    "State": { "Running": true, "Health": { "Status": "healthy" } }
                }))
                .unwrap(),
            ),
            ("DELETE", "/containers/oldcid123456?force=true") => (204, Vec::new()),
            other => panic!("unexpected mock docker request: {:?}", other),
        }
    }))
    .await;

    docker::run_docker_self_update_helper_with_timings(
        &server.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await
    .expect("multi-network helper should succeed");

    let reqs = server.recorded();
    let summary: Vec<(&str, &str)> = reqs
        .iter()
        .map(|r| (r.method.as_str(), r.path.as_str()))
        .collect();

    assert_eq!(summary[0], ("GET", "/containers/oldcid123456/json"));
    assert_eq!(summary[1], ("POST", "/containers/oldcid123456/stop?t=25"));
    assert_eq!(summary[2], ("GET", "/containers/oldcid123456/json"));
    assert!(summary[3]
        .1
        .starts_with("/containers/oldcid123456/rename?name=strmflow%2Drollback%2D"));
    assert_eq!(summary[4], ("POST", "/containers/create?name=strmflow"));
    assert_eq!(summary[5], ("POST", "/networks/alpha%5Fnet/connect"));
    assert_eq!(summary[6], ("POST", "/networks/zeta%5Fnet/connect"));
    assert_eq!(summary[7], ("POST", "/containers/newcid999999/start"));
    assert_eq!(summary[8], ("GET", "/containers/newcid999999/json"));
    assert_eq!(
        summary[9],
        ("DELETE", "/containers/oldcid123456?force=true")
    );

    let create_body: Value = serde_json::from_slice(&reqs[4].body).unwrap();
    let endpoints = create_body
        .pointer("/NetworkingConfig/EndpointsConfig")
        .and_then(Value::as_object)
        .unwrap();
    assert_eq!(endpoints.len(), 1);
    assert!(endpoints.contains_key("primary_net"));

    let alpha_connect: Value = serde_json::from_slice(&reqs[5].body).unwrap();
    assert_eq!(alpha_connect["Container"], json!("newcid999999"));
    assert_eq!(
        alpha_connect.pointer("/EndpointConfig/IPAMConfig/IPv4Address"),
        Some(&json!("172.30.0.10"))
    );
    assert_eq!(
        alpha_connect.pointer("/EndpointConfig/Aliases"),
        Some(&json!(["strmflow-alpha"]))
    );
}

#[tokio::test]
async fn test_helper_aborts_before_rename_on_stop_failure_or_still_running() {
    // Case A: stop returns HTTP 500.
    let server_500 = MockDockerServer::start(Arc::new(|req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/oldcid123456/json") => (
                200,
                serde_json::to_vec(&multi_network_inspect(true)).unwrap(),
            ),
            ("POST", "/containers/oldcid123456/stop?t=25") => (500, b"daemon stop error".to_vec()),
            other => panic!("should have aborted before {:?}", other),
        }
    }))
    .await;

    let res = docker::run_docker_self_update_helper_with_timings(
        &server_500.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await;
    assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
    let outcome = res.expect("stop 500 should abort cleanly with exit code 0");
    match outcome {
        docker::HelperOutcome::Aborted(msg) => assert!(msg.contains("500"), "got: {}", msg),
        other => panic!("expected Aborted outcome, got {:?}", other),
    }
    assert!(server_500
        .recorded()
        .iter()
        .all(|r| !r.path.contains("/rename") && !r.path.contains("/create")));

    // Case B: stop returns 204 but post-stop inspect reports State.Running == true.
    let server_running = MockDockerServer::start(Arc::new(|req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/oldcid123456/json") => (
                200,
                serde_json::to_vec(&multi_network_inspect(true)).unwrap(),
            ),
            ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
            other => panic!("should have aborted before {:?}", other),
        }
    }))
    .await;

    let res = docker::run_docker_self_update_helper_with_timings(
        &server_running.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await;
    assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
    let outcome = res.expect("still-running container should abort cleanly with exit code 0");
    match outcome {
        docker::HelperOutcome::Aborted(msg) => {
            assert!(msg.contains("State.Running"), "got: {}", msg)
        }
        other => panic!("expected Aborted outcome, got {:?}", other),
    }
    assert!(server_running
        .recorded()
        .iter()
        .all(|r| !r.path.contains("/rename")
            && !r.path.contains("/create")
            && !r.path.contains("/start")));

    // Case C: stop returns 304 (already stopped) and inspect confirms Running == false.
    let server_304 = MockDockerServer::start(Arc::new(|req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/oldcid123456/json") => (
                200,
                serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
            ),
            ("POST", "/containers/oldcid123456/stop?t=25") => (304, Vec::new()),
            ("POST", p) if p.starts_with("/containers/oldcid123456/rename?name=") => {
                (204, Vec::new())
            }
            ("POST", "/containers/create?name=strmflow") => (
                201,
                serde_json::to_vec(&json!({ "Id": "newcid304" })).unwrap(),
            ),
            ("POST", "/networks/alpha%5Fnet/connect")
            | ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
            ("POST", "/containers/newcid304/start") => (204, Vec::new()),
            ("GET", "/containers/newcid304/json") => (
                200,
                serde_json::to_vec(&json!({ "State": { "Running": true } })).unwrap(),
            ),
            ("DELETE", "/containers/oldcid123456?force=true") => (204, Vec::new()),
            other => panic!("unexpected request: {:?}", other),
        }
    }))
    .await;

    docker::run_docker_self_update_helper_with_timings(
        &server_304.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await
    .expect("304 already stopped should proceed");
}

#[tokio::test]
async fn test_helper_rolls_back_on_create_parse_errors() {
    for (label, create_body) in [
        ("malformed_json", b"not-valid-json".to_vec()),
        (
            "missing_id",
            serde_json::to_vec(&json!({ "Warnings": [] })).unwrap(),
        ),
    ] {
        let body_clone = create_body.clone();
        let server = MockDockerServer::start(Arc::new(move |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
                ),
                ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                ("POST", p) if p.starts_with("/containers/oldcid123456/rename?name=") => {
                    (204, Vec::new())
                }
                ("POST", "/containers/create?name=strmflow") => (201, body_clone.clone()),
                ("GET", "/containers/strmflow/json") => (404, b"no such container".to_vec()),
                ("POST", "/containers/oldcid123456/start") => (204, Vec::new()),
                other => panic!("unexpected request in {}: {:?}", label, other),
            }
        }))
        .await;

        let res = docker::run_docker_self_update_helper_with_timings(
            &server.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await;
        assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
        match res.expect("create parse error should recover via rollback and exit 0") {
            docker::HelperOutcome::RecoveredRollback(msg) => {
                assert!(msg.contains("已自动回滚原容器"), "got: {}", msg)
            }
            other => panic!("expected RecoveredRollback, got {:?}", other),
        }

        let reqs = server.recorded();
        assert!(
            reqs.iter()
                .any(|r| r.method == "POST"
                    && r.path == "/containers/oldcid123456/rename?name=strmflow"),
            "{}: must rename old container back",
            label
        );
        assert!(
            reqs.iter()
                .any(|r| r.method == "POST" && r.path == "/containers/oldcid123456/start"),
            "{}: must restart old container",
            label
        );
    }
}

#[tokio::test]
async fn test_helper_rolls_back_and_cleans_up_on_network_start_and_health_errors() {
    #[derive(Clone, Copy)]
    enum FailStage {
        NetworkConnect,
        Start,
        Healthcheck,
    }

    for stage in [
        FailStage::NetworkConnect,
        FailStage::Start,
        FailStage::Healthcheck,
    ] {
        let server = MockDockerServer::start(Arc::new(move |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
                ),
                ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                ("POST", p) if p.starts_with("/containers/oldcid123456/rename?name=") => {
                    (204, Vec::new())
                }
                ("POST", "/containers/create?name=strmflow") => (
                    201,
                    serde_json::to_vec(&json!({ "Id": "newcidfail" })).unwrap(),
                ),
                ("POST", "/networks/alpha%5Fnet/connect") => match stage {
                    FailStage::NetworkConnect => (500, b"network connect failed".to_vec()),
                    _ => (200, Vec::new()),
                },
                ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
                ("POST", "/containers/newcidfail/start") => match stage {
                    FailStage::Start => (500, b"port conflict".to_vec()),
                    _ => (204, Vec::new()),
                },
                ("GET", "/containers/newcidfail/json") => (
                    200,
                    serde_json::to_vec(&json!({
                        "State": { "Running": true, "Health": { "Status": "unhealthy" } }
                    }))
                    .unwrap(),
                ),
                ("DELETE", "/containers/newcidfail?force=true") => (204, Vec::new()),
                ("POST", "/containers/oldcid123456/start") => (204, Vec::new()),
                other => panic!("unexpected request: {:?}", other),
            }
        }))
        .await;

        let res = docker::run_docker_self_update_helper_with_timings(
            &server.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await;
        assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
        match res.expect("post-rename failure should recover via rollback and exit 0") {
            docker::HelperOutcome::RecoveredRollback(msg) => {
                assert!(msg.contains("已自动回滚原容器"), "got: {}", msg)
            }
            other => panic!("expected RecoveredRollback, got {:?}", other),
        }

        let reqs = server.recorded();
        assert!(reqs
            .iter()
            .any(|r| r.method == "DELETE" && r.path == "/containers/newcidfail?force=true"));
        assert!(reqs.iter().any(|r| {
            r.method == "POST" && r.path == "/containers/oldcid123456/rename?name=strmflow"
        }));
        assert!(reqs
            .iter()
            .any(|r| r.method == "POST" && r.path == "/containers/oldcid123456/start"));
        if matches!(stage, FailStage::NetworkConnect) {
            assert!(reqs
                .iter()
                .all(|r| r.path != "/containers/newcidfail/start"));
        }
    }
}

#[tokio::test]
async fn test_helper_no_healthcheck_requires_consecutive_running_checks() {
    let polls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let polls_srv = Arc::clone(&polls);
    let server = MockDockerServer::start(Arc::new(move |req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/oldcid123456/json") => (
                200,
                serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
            ),
            ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
            ("POST", p) if p.starts_with("/containers/oldcid123456/rename?name=") => {
                (204, Vec::new())
            }
            ("POST", "/containers/create?name=strmflow") => (
                201,
                serde_json::to_vec(&json!({ "Id": "newcidcrash" })).unwrap(),
            ),
            ("POST", "/networks/alpha%5Fnet/connect")
            | ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
            ("POST", "/containers/newcidcrash/start") => (204, Vec::new()),
            ("GET", "/containers/newcidcrash/json") => {
                let count = polls_srv.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let running = count == 0;
                (
                    200,
                    serde_json::to_vec(&json!({ "State": { "Running": running } })).unwrap(),
                )
            }
            ("DELETE", "/containers/newcidcrash?force=true") => (204, Vec::new()),
            ("POST", "/containers/oldcid123456/start") => (204, Vec::new()),
            other => panic!("unexpected request: {:?}", other),
        }
    }))
    .await;

    let res = docker::run_docker_self_update_helper_with_timings(
        &server.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await;
    assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
    match res.expect("container crashing on second poll should rollback cleanly and exit 0") {
        docker::HelperOutcome::RecoveredRollback(msg) => {
            assert!(msg.contains("已自动回滚原容器"), "got: {}", msg)
        }
        other => panic!("expected RecoveredRollback, got {:?}", other),
    }
    assert_eq!(polls.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert!(server
        .recorded()
        .iter()
        .any(|r| r.method == "POST" && r.path == "/containers/oldcid123456/start"));
}

#[tokio::test]
async fn test_helper_post_cutover_cleanup_failure_warns_without_failing_update() {
    use std::io::Write;

    #[derive(Clone)]
    struct SharedBufWriter(Arc<Mutex<Vec<u8>>>);

    struct BufGuard(Arc<Mutex<Vec<u8>>>);

    impl Write for BufGuard {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for SharedBufWriter {
        type Writer = BufGuard;

        fn make_writer(&'a self) -> Self::Writer {
            BufGuard(Arc::clone(&self.0))
        }
    }

    let server = MockDockerServer::start(Arc::new(|req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/oldcid123456/json") => (
                200,
                serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
            ),
            ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
            ("POST", p) if p.starts_with("/containers/oldcid123456/rename?name=") => {
                (204, Vec::new())
            }
            ("POST", "/containers/create?name=strmflow") => (
                201,
                serde_json::to_vec(&json!({ "Id": "newcid_ok" })).unwrap(),
            ),
            ("POST", "/networks/alpha%5Fnet/connect")
            | ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
            ("POST", "/containers/newcid%5Fok/start") => (204, Vec::new()),
            ("GET", "/containers/newcid%5Fok/json") => (
                200,
                serde_json::to_vec(&json!({ "State": { "Running": true } })).unwrap(),
            ),
            ("DELETE", "/containers/oldcid123456?force=true") => {
                (500, b"device or resource busy".to_vec())
            }
            other => panic!("unexpected request: {:?}", other),
        }
    }))
    .await;

    let captured = Arc::new(Mutex::new(Vec::new()));
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(tracing::Level::INFO)
        .with_writer(SharedBufWriter(Arc::clone(&captured)))
        .finish();

    // Keep thread-local subscriber active across awaits so parallel tests cannot cache Interest::never().
    let _guard = tracing::subscriber::set_default(subscriber);
    tracing::callsite::rebuild_interest_cache();
    docker::run_docker_self_update_helper_with_timings(
        &server.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await
    .expect("post-cutover old container delete failure should warn without failing update");

    let logs = String::from_utf8_lossy(&captured.lock().unwrap()).to_string();
    assert!(logs.contains("WARN"), "expected WARN log, got:\n{}", logs);
    assert!(
        logs.contains("cleanup_old_container"),
        "expected cleanup_old_container stage in logs, got:\n{}",
        logs
    );
    assert!(
        logs.contains("device or resource busy"),
        "expected error body in warning log, got:\n{}",
        logs
    );
}

#[tokio::test]
async fn test_helper_healthcheck_respects_start_period_before_becoming_healthy() {
    let polls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let polls_srv = Arc::clone(&polls);
    let server = MockDockerServer::start(Arc::new(move |req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/oldcid123456/json") => (
                200,
                serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
            ),
            ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
            ("POST", p)
                if p.starts_with("/containers/oldcid123456/rename?name=strmflow%2Drollback%2D") =>
            {
                (204, Vec::new())
            }
            ("POST", "/containers/create?name=strmflow") => (
                201,
                serde_json::to_vec(&json!({ "Id": "newcidstartperiod" })).unwrap(),
            ),
            ("POST", "/networks/alpha%5Fnet/connect")
            | ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
            ("POST", "/containers/newcidstartperiod/start") => (204, Vec::new()),
            ("GET", "/containers/newcidstartperiod/json") => {
                let count = polls_srv.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let health_status = if count < 5 { "starting" } else { "healthy" };
                (
                    200,
                    serde_json::to_vec(&json!({
                        "Config": {
                            "Healthcheck": {
                                "StartPeriod": 6_000_000_000u64
                            }
                        },
                        "State": {
                            "Running": true,
                            "Health": { "Status": health_status }
                        }
                    }))
                    .unwrap(),
                )
            }
            ("DELETE", "/containers/oldcid123456?force=true") => (204, Vec::new()),
            other => panic!("unexpected request: {:?}", other),
        }
    }))
    .await;

    // fast_timings() has health_max_attempts = 3, so reaching healthy on poll 6 proves
    // Config.Healthcheck.StartPeriod extended the polling budget while starting.
    docker::run_docker_self_update_helper_with_timings(
        &server.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await
    .expect("StartPeriod should allow starting container to become healthy after base attempts");
    assert_eq!(polls.load(std::sync::atomic::Ordering::SeqCst), 6);
}
