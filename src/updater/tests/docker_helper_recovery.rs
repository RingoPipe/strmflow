use super::super::*;
use super::fixtures::docker_mock::*;
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixListener;

#[tokio::test]
async fn test_helper_surfaces_rollback_rename_and_start_errors() {
    let server = MockDockerServer::start(Arc::new(|req| {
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
            ("POST", "/containers/create?name=strmflow") => (500, b"create failure".to_vec()),
            ("GET", "/containers/strmflow/json") => (404, b"no such container".to_vec()),
            ("POST", "/containers/oldcid123456/rename?name=strmflow") => {
                (500, b"rename conflict".to_vec())
            }
            ("POST", "/containers/oldcid123456/start") => (500, b"start daemon failure".to_vec()),
            other => panic!("unexpected request: {:?}", other),
        }
    }))
    .await;

    let err = docker::run_docker_self_update_helper_with_timings(
        &server.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await
    .expect_err("failed deploy with failed rollback must surface both errors");
    let msg = err.to_string();
    assert!(
        msg.contains("创建新容器失败"),
        "missing deploy error: {}",
        msg
    );
    assert!(
        msg.contains("自动回滚原容器失败"),
        "missing rollback error marker: {}",
        msg
    );
    assert!(
        msg.contains("rename conflict"),
        "missing rename error: {}",
        msg
    );
    assert!(
        msg.contains("start daemon failure"),
        "missing start error: {}",
        msg
    );
    assert!(
        !msg.contains("已自动回滚原容器"),
        "must not claim rollback succeeded: {}",
        msg
    );
}

#[tokio::test]
async fn test_helper_rollback_surfaces_failed_replacement_delete_and_accepts_404_and_304() {
    // Failed replacement DELETE (HTTP 500) must surface as a rollback failure.
    let server_del_500 = MockDockerServer::start(Arc::new(|req| {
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
                serde_json::to_vec(&json!({ "Id": "newcid_del500" })).unwrap(),
            ),
            ("POST", "/networks/alpha%5Fnet/connect")
            | ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
            ("POST", "/containers/newcid%5Fdel500/start") => (500, b"port conflict".to_vec()),
            ("DELETE", "/containers/newcid%5Fdel500?force=true") => (500, b"removal busy".to_vec()),
            ("POST", "/containers/oldcid123456/start") => (204, Vec::new()),
            other => panic!("unexpected request: {:?}", other),
        }
    }))
    .await;

    let err = docker::run_docker_self_update_helper_with_timings(
        &server_del_500.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await
    .expect_err("failed replacement delete must fail rollback");
    let msg = err.to_string();
    assert!(msg.contains("删除失败的新容器"), "got: {}", msg);
    assert!(msg.contains("removal busy"), "got: {}", msg);
    assert!(msg.contains("自动回滚原容器失败"), "got: {}", msg);
    assert!(!msg.contains("已自动回滚原容器"), "got: {}", msg);

    // DELETE 404 (already absent) and rollback start 304 (already started) are accepted as success.
    let server_404_304 = MockDockerServer::start(Arc::new(|req| {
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
                serde_json::to_vec(&json!({ "Id": "newcid_404" })).unwrap(),
            ),
            ("POST", "/networks/alpha%5Fnet/connect")
            | ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
            ("POST", "/containers/newcid%5F404/start") => (500, b"port conflict".to_vec()),
            ("DELETE", "/containers/newcid%5F404?force=true") => (404, b"not found".to_vec()),
            ("POST", "/containers/oldcid123456/start") => (304, Vec::new()),
            other => panic!("unexpected request: {:?}", other),
        }
    }))
    .await;

    let res = docker::run_docker_self_update_helper_with_timings(
        &server_404_304.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await;
    assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
    match res.expect("start failure should roll back cleanly on 404/304 and exit 0") {
        docker::HelperOutcome::RecoveredRollback(msg) => {
            assert!(msg.contains("已自动回滚原容器"), "got: {}", msg);
            assert!(!msg.contains("自动回滚原容器失败"), "got: {}", msg);
        }
        other => panic!("expected RecoveredRollback, got {:?}", other),
    }
}

#[tokio::test]
async fn test_helper_rollback_reports_single_step_rename_or_start_failure() {
    for (fail_rename, fail_start, expected_fragment) in [
        (true, false, "恢复原容器名称失败"),
        (false, true, "启动原容器失败"),
    ] {
        let server = MockDockerServer::start(Arc::new(move |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
                ),
                ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                ("POST", p)
                    if p.starts_with(
                        "/containers/oldcid123456/rename?name=strmflow%2Drollback%2D",
                    ) =>
                {
                    (204, Vec::new())
                }
                ("POST", "/containers/create?name=strmflow") => (500, b"create failure".to_vec()),
                ("GET", "/containers/strmflow/json") => (404, b"no such container".to_vec()),
                ("POST", "/containers/oldcid123456/rename?name=strmflow") => {
                    if fail_rename {
                        (409, b"name already in use".to_vec())
                    } else {
                        (204, Vec::new())
                    }
                }
                ("POST", "/containers/oldcid123456/start") => {
                    if fail_start {
                        (500, b"cannot start container".to_vec())
                    } else {
                        (204, Vec::new())
                    }
                }
                other => panic!("unexpected request: {:?}", other),
            }
        }))
        .await;

        let err = docker::run_docker_self_update_helper_with_timings(
            &server.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await
        .expect_err("single rollback step failure must not claim rollback succeeded");
        let msg = err.to_string();
        assert!(msg.contains("自动回滚原容器失败"), "got: {}", msg);
        assert!(msg.contains(expected_fragment), "got: {}", msg);
        assert!(!msg.contains("已自动回滚原容器"), "got: {}", msg);
    }
}

#[tokio::test]
async fn test_helper_rename_failure_recovery_reports_restart_success_and_failure() {
    // Rename fails, restart succeeds (304 already started).
    let server_recovered = MockDockerServer::start(Arc::new(|req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/oldcid123456/json") => (
                200,
                serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
            ),
            ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
            ("POST", p)
                if p.starts_with("/containers/oldcid123456/rename?name=strmflow%2Drollback%2D") =>
            {
                (409, b"rename denied".to_vec())
            }
            ("POST", "/containers/oldcid123456/start") => (304, Vec::new()),
            other => panic!("unexpected request: {:?}", other),
        }
    }))
    .await;

    let res = docker::run_docker_self_update_helper_with_timings(
        &server_recovered.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await;
    assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
    match res.expect("rename failure with verified restart should exit 0") {
        docker::HelperOutcome::RecoveredRollback(msg) => {
            assert!(msg.contains("rename denied"), "got: {}", msg);
            assert!(msg.contains("已恢复原容器运行"), "got: {}", msg);
            assert!(!msg.contains("恢复原容器运行失败"), "got: {}", msg);
        }
        other => panic!("expected RecoveredRollback, got {:?}", other),
    }

    // Rename fails and recovery start also fails (HTTP 500).
    let server_stopped = MockDockerServer::start(Arc::new(|req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/oldcid123456/json") => (
                200,
                serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
            ),
            ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
            ("POST", p)
                if p.starts_with("/containers/oldcid123456/rename?name=strmflow%2Drollback%2D") =>
            {
                (409, b"rename denied".to_vec())
            }
            ("POST", "/containers/oldcid123456/start") => (500, b"daemon crashed".to_vec()),
            other => panic!("unexpected request: {:?}", other),
        }
    }))
    .await;

    let err = docker::run_docker_self_update_helper_with_timings(
        &server_stopped.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await
    .expect_err("rename + restart failure must report container remains stopped");
    let msg = err.to_string();
    assert!(msg.contains("rename denied"), "got: {}", msg);
    assert!(msg.contains("且恢复原容器运行失败"), "got: {}", msg);
    assert!(msg.contains("daemon crashed"), "got: {}", msg);
    assert!(!msg.contains("已恢复原容器运行"), "got: {}", msg);
}

#[tokio::test]
async fn test_helper_surfaces_rollback_delete_new_container_failure() {
    let server = MockDockerServer::start(Arc::new(|req| {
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
                serde_json::to_vec(&json!({ "Id": "newciddelfail" })).unwrap(),
            ),
            ("POST", "/networks/alpha%5Fnet/connect")
            | ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
            ("POST", "/containers/newciddelfail/start") => (204, Vec::new()),
            ("GET", "/containers/newciddelfail/json") => (
                200,
                serde_json::to_vec(&json!({
                    "State": { "Running": true, "Health": { "Status": "unhealthy" } }
                }))
                .unwrap(),
            ),
            ("DELETE", "/containers/newciddelfail?force=true") => {
                (500, b"device or resource busy".to_vec())
            }
            ("POST", "/containers/oldcid123456/rename?name=strmflow") => (204, Vec::new()),
            ("POST", "/containers/oldcid123456/start") => (204, Vec::new()),
            other => panic!("unexpected request: {:?}", other),
        }
    }))
    .await;

    let err = docker::run_docker_self_update_helper_with_timings(
        &server.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await
    .expect_err("DELETE failure during rollback must not report rollback success");
    let msg = err.to_string();
    assert!(
        !msg.contains("已自动回滚原容器"),
        "must not claim clean rollback when DELETE failed: {}",
        msg
    );
    assert!(
        msg.contains("自动回滚原容器失败")
            && msg.contains("newciddelfail")
            && msg.contains("device or resource busy"),
        "expected DELETE failure details in error, got: {}",
        msg
    );
}

#[tokio::test]
async fn test_helper_restarts_container_on_post_stop_inspect_non_200_and_bad_json() {
    for (label, inspect_resp) in [
        ("non_200", (500u16, b"inspect unavailable".to_vec())),
        ("malformed_json", (200u16, b"{bad-json".to_vec())),
    ] {
        let inspect_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let inspect_calls_srv = Arc::clone(&inspect_calls);
        let resp_clone = inspect_resp.clone();
        let server = MockDockerServer::start(Arc::new(move |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => {
                    let call = inspect_calls_srv.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if call == 0 {
                        (
                            200,
                            serde_json::to_vec(&multi_network_inspect(true)).unwrap(),
                        )
                    } else {
                        resp_clone.clone()
                    }
                }
                ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                ("POST", "/containers/oldcid123456/start") => (204, Vec::new()),
                other => panic!("unexpected request in {}: {:?}", label, other),
            }
        }))
        .await;

        let captured = Arc::new(Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::INFO)
            .with_writer(TestLogWriter(Arc::clone(&captured)))
            .finish();

        // Keep thread-local subscriber active across awaits so parallel tests cannot cache Interest::never().
        let _guard = tracing::subscriber::set_default(subscriber);
        tracing::callsite::rebuild_interest_cache();
        let res = docker::run_docker_self_update_helper_with_timings(
            &server.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await;
        assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
        match res.expect("post-stop inspect error with verified restart should exit 0") {
            docker::HelperOutcome::RecoveredRollback(msg) => {
                assert!(
                    msg.contains("已恢复原容器运行"),
                    "{}: expected restart confirmation in reason, got: {}",
                    label,
                    msg
                );
            }
            other => panic!("{}: expected RecoveredRollback, got {:?}", label, other),
        }
        assert!(
            server
                .recorded()
                .iter()
                .any(|r| r.method == "POST" && r.path == "/containers/oldcid123456/start"),
            "{}: must call restart_stopped_container",
            label
        );
        let logs = String::from_utf8_lossy(&captured.lock().unwrap()).to_string();
        assert!(
            logs.contains("recovery_state=\"old_container_restarted\"")
                || logs.contains("recovery_state=old_container_restarted"),
            "{}: expected recovery_state log, got:\n{}",
            label,
            logs
        );
    }
}

#[tokio::test]
async fn test_helper_restarts_container_on_post_stop_inspect_timeout() {
    let temp_dir = tempfile::tempdir().expect("create tempdir for timeout mock socket");
    let socket_path = temp_dir.path().join("docker-timeout.sock");
    let listener = UnixListener::bind(&socket_path).expect("bind timeout mock unix socket");
    let sock_str = socket_path.to_string_lossy().to_string();
    let recorded = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let recorded_srv = Arc::clone(&recorded);
    let inspect_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let inspect_calls_srv = Arc::clone(&inspect_calls);

    let handle = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let recorded = Arc::clone(&recorded_srv);
            let inspect_calls = Arc::clone(&inspect_calls_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let Ok(n) = stream.read(&mut buf).await else {
                    return;
                };
                let head = String::from_utf8_lossy(&buf[..n]);
                let mut parts = head.lines().next().unwrap_or("").split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("").to_string();
                recorded
                    .lock()
                    .unwrap()
                    .push((method.clone(), path.clone()));

                match (method.as_str(), path.as_str()) {
                    ("GET", "/containers/oldcid123456/json") => {
                        let call = inspect_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        if call == 0 {
                            let body = serde_json::to_vec(&multi_network_inspect(true)).unwrap();
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(resp.as_bytes()).await;
                            let _ = stream.write_all(&body).await;
                        } else {
                            tokio::time::sleep(Duration::from_secs(2)).await;
                        }
                    }
                    ("POST", "/containers/oldcid123456/stop?t=25")
                    | ("POST", "/containers/oldcid123456/start") => {
                        let _ = stream
                            .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                            .await;
                    }
                    other => panic!("unexpected timeout test request: {:?}", other),
                }
                let _ = stream.shutdown().await;
            });
        }
    });

    let captured = Arc::new(Mutex::new(Vec::new()));
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(tracing::Level::INFO)
        .with_writer(TestLogWriter(Arc::clone(&captured)))
        .finish();

    // Keep thread-local subscriber active across awaits so parallel tests cannot cache Interest::never().
    let _guard = tracing::subscriber::set_default(subscriber);
    tracing::callsite::rebuild_interest_cache();
    let mut timings = fast_timings();
    timings.stop_inspect_timeout = Duration::from_millis(80);
    let res = docker::run_docker_self_update_helper_with_timings(
        &sock_str,
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        timings,
    )
    .await;
    assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
    match res.expect("post-stop inspect timeout with verified restart should exit 0") {
        docker::HelperOutcome::RecoveredRollback(msg) => {
            assert!(msg.contains("已恢复原容器运行"), "got: {}", msg)
        }
        other => panic!("expected RecoveredRollback, got {:?}", other),
    }
    assert!(recorded
        .lock()
        .unwrap()
        .iter()
        .any(|(m, p)| m == "POST" && p == "/containers/oldcid123456/start"));
    let logs = String::from_utf8_lossy(&captured.lock().unwrap()).to_string();
    assert!(
        logs.contains("old_container_restarted"),
        "expected recovery_state in logs, got:\n{}",
        logs
    );
    handle.abort();
}

#[tokio::test]
async fn test_helper_cleans_up_untracked_replacement_on_create_malformed_json() {
    let untracked_deleted = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let deleted_srv = Arc::clone(&untracked_deleted);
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
            ("POST", "/containers/create?name=strmflow") => (201, b"{truncated".to_vec()),
            ("GET", "/containers/strmflow/json") => (
                200,
                serde_json::to_vec(&json!({
                    "Id": "untracked_new_01",
                    "Name": "/strmflow"
                }))
                .unwrap(),
            ),
            ("DELETE", "/containers/untracked%5Fnew%5F01?force=true") => {
                deleted_srv.store(true, std::sync::atomic::Ordering::SeqCst);
                (204, Vec::new())
            }
            ("POST", "/containers/oldcid123456/rename?name=strmflow") => {
                if deleted_srv.load(std::sync::atomic::Ordering::SeqCst) {
                    (204, Vec::new())
                } else {
                    (409, b"name already in use".to_vec())
                }
            }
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
    match res.expect("malformed create JSON should roll back cleanly and exit 0") {
        docker::HelperOutcome::RecoveredRollback(msg) => {
            assert!(msg.contains("已自动回滚原容器"), "got: {}", msg)
        }
        other => panic!("expected RecoveredRollback, got {:?}", other),
    }
    assert!(untracked_deleted.load(std::sync::atomic::Ordering::SeqCst));
    let reqs = server.recorded();
    let del_pos = reqs
        .iter()
        .position(|r| {
            r.method == "DELETE" && r.path == "/containers/untracked%5Fnew%5F01?force=true"
        })
        .expect("untracked replacement must be deleted");
    let rename_pos = reqs
        .iter()
        .position(|r| {
            r.method == "POST" && r.path == "/containers/oldcid123456/rename?name=strmflow"
        })
        .expect("old container must be renamed back");
    assert!(del_pos < rename_pos, "delete must precede rollback rename");
}

#[tokio::test]
async fn test_helper_cleans_up_untracked_replacement_on_create_timeout() {
    let temp_dir = tempfile::tempdir().expect("create tempdir for create timeout mock socket");
    let socket_path = temp_dir.path().join("docker-create-timeout.sock");
    let listener = UnixListener::bind(&socket_path).expect("bind create timeout unix socket");
    let sock_str = socket_path.to_string_lossy().to_string();
    let untracked_deleted = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let deleted_srv = Arc::clone(&untracked_deleted);

    let handle = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let deleted = Arc::clone(&deleted_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let Ok(n) = stream.read(&mut buf).await else {
                    return;
                };
                let head = String::from_utf8_lossy(&buf[..n]);
                let mut parts = head.lines().next().unwrap_or("").split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("").to_string();

                let write_json = |status: u16, reason: &str, body: Vec<u8>| {
                    let mut out = format!(
                        "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        status,
                        reason,
                        body.len()
                    )
                    .into_bytes();
                    out.extend_from_slice(&body);
                    out
                };

                match (method.as_str(), path.as_str()) {
                    ("GET", "/containers/oldcid123456/json") => {
                        let body = serde_json::to_vec(&multi_network_inspect(false)).unwrap();
                        let _ = stream.write_all(&write_json(200, "OK", body)).await;
                    }
                    ("POST", "/containers/oldcid123456/stop?t=25") => {
                        let _ = stream
                            .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                            .await;
                    }
                    ("POST", p)
                        if p.starts_with(
                            "/containers/oldcid123456/rename?name=strmflow%2Drollback%2D",
                        ) =>
                    {
                        let _ = stream
                            .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                            .await;
                    }
                    ("POST", "/containers/create?name=strmflow") => {
                        tokio::time::sleep(Duration::from_secs(2)).await;
                    }
                    ("GET", "/containers/strmflow/json") => {
                        let body = serde_json::to_vec(&json!({
                            "Id": "untracked_timeout_02",
                            "Name": "/strmflow"
                        }))
                        .unwrap();
                        let _ = stream.write_all(&write_json(200, "OK", body)).await;
                    }
                    ("DELETE", "/containers/untracked%5Ftimeout%5F02?force=true") => {
                        deleted.store(true, std::sync::atomic::Ordering::SeqCst);
                        let _ = stream
                            .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                            .await;
                    }
                    ("POST", "/containers/oldcid123456/rename?name=strmflow") => {
                        if deleted.load(std::sync::atomic::Ordering::SeqCst) {
                            let _ = stream
                                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                                .await;
                        } else {
                            let _ = stream
                                .write_all(&write_json(
                                    409,
                                    "Conflict",
                                    b"name already in use".to_vec(),
                                ))
                                .await;
                        }
                    }
                    ("POST", "/containers/oldcid123456/start") => {
                        let _ = stream
                            .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                            .await;
                    }
                    other => panic!("unexpected create timeout request: {:?}", other),
                }
                let _ = stream.shutdown().await;
            });
        }
    });

    let mut timings = fast_timings();
    timings.create_timeout = Duration::from_millis(80);
    let res = docker::run_docker_self_update_helper_with_timings(
        &sock_str,
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        timings,
    )
    .await;
    assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
    match res.expect("create timeout should roll back cleanly and exit 0") {
        docker::HelperOutcome::RecoveredRollback(msg) => {
            assert!(msg.contains("已自动回滚原容器"), "got: {}", msg)
        }
        other => panic!("expected RecoveredRollback, got {:?}", other),
    }
    assert!(untracked_deleted.load(std::sync::atomic::Ordering::SeqCst));
    handle.abort();
}

#[tokio::test]
async fn test_helper_reentry_cleans_up_rollback_when_replacement_is_healthy() {
    let server = MockDockerServer::start(Arc::new(|req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/oldcid123456/json") => (
                200,
                serde_json::to_vec(&json!({
                    "Id": "oldcid123456",
                    "Name": "/strmflow-rollback-0123456789abcdef0123456789abcdef",
                    "State": { "Running": false }
                }))
                .unwrap(),
            ),
            ("GET", "/containers/strmflow/json") => (
                200,
                serde_json::to_vec(&json!({
                    "Id": "newcidhealthy99",
                    "Name": "/strmflow",
                    "Config": { "Image": "ghcr.io/ringopipe/strmflow:latest" },
                    "State": {
                        "Running": true,
                        "Health": { "Status": "healthy" }
                    }
                }))
                .unwrap(),
            ),
            ("DELETE", "/containers/oldcid123456?force=true") => (204, Vec::new()),
            other => panic!("unexpected healthy reentry request: {:?}", other),
        }
    }))
    .await;

    let outcome = docker::run_docker_self_update_helper_with_timings(
        &server.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await
    .expect("reentry with healthy replacement should clean up rollback container and exit 0");
    assert_eq!(outcome, docker::HelperOutcome::Completed);

    let reqs = server.recorded();
    assert!(reqs
        .iter()
        .any(|r| r.method == "DELETE" && r.path == "/containers/oldcid123456?force=true"));
    assert!(reqs.iter().all(|r| !r.path.contains("/rename")));
}

#[tokio::test]
async fn test_helper_reentry_rolls_back_when_replacement_unhealthy_or_missing() {
    // Case 1: unhealthy replacement holds original name.
    let server_unhealthy = MockDockerServer::start(Arc::new(|req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/oldcid123456/json") => (
                200,
                serde_json::to_vec(&json!({
                    "Id": "oldcid123456",
                    "Name": "/strmflow-rollback-0123456789abcdef0123456789abcdef",
                    "State": { "Running": false }
                }))
                .unwrap(),
            ),
            ("GET", "/containers/strmflow/json") => (
                200,
                serde_json::to_vec(&json!({
                    "Id": "badnewcid88",
                    "Name": "/strmflow",
                    "Config": { "Image": "ghcr.io/ringopipe/strmflow:latest" },
                    "State": {
                        "Running": true,
                        "Health": { "Status": "unhealthy" }
                    }
                }))
                .unwrap(),
            ),
            ("DELETE", "/containers/badnewcid88?force=true") => (204, Vec::new()),
            ("POST", "/containers/oldcid123456/rename?name=strmflow") => (204, Vec::new()),
            ("POST", "/containers/oldcid123456/start") => (204, Vec::new()),
            other => panic!("unexpected unhealthy reentry request: {:?}", other),
        }
    }))
    .await;

    let outcome = docker::run_docker_self_update_helper_with_timings(
        &server_unhealthy.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await
    .expect("reentry rollback with unhealthy replacement should recover and exit 0");
    assert!(matches!(
        outcome,
        docker::HelperOutcome::RecoveredRollback(_)
    ));

    let reqs = server_unhealthy.recorded();
    assert!(reqs
        .iter()
        .any(|r| r.method == "DELETE" && r.path == "/containers/badnewcid88?force=true"));
    assert!(reqs.iter().any(|r| {
        r.method == "POST" && r.path == "/containers/oldcid123456/rename?name=strmflow"
    }));
    assert!(reqs
        .iter()
        .any(|r| r.method == "POST" && r.path == "/containers/oldcid123456/start"));

    // Case 2: original name is absent (404) after crash right after rename.
    let server_absent = MockDockerServer::start(Arc::new(|req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/oldcid123456/json") => (
                200,
                serde_json::to_vec(&json!({
                    "Id": "oldcid123456",
                    "Name": "/strmflow-rollback-0123456789abcdef0123456789abcdef",
                    "State": { "Running": false }
                }))
                .unwrap(),
            ),
            ("GET", "/containers/strmflow/json") => (404, b"no such container".to_vec()),
            ("POST", "/containers/oldcid123456/rename?name=strmflow") => (204, Vec::new()),
            ("POST", "/containers/oldcid123456/start") => (204, Vec::new()),
            other => panic!("unexpected absent reentry request: {:?}", other),
        }
    }))
    .await;

    let absent_outcome = docker::run_docker_self_update_helper_with_timings(
        &server_absent.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await
    .expect("reentry rollback with absent replacement should recover and exit 0");
    assert!(matches!(
        absent_outcome,
        docker::HelperOutcome::RecoveredRollback(_)
    ));

    let absent_reqs = server_absent.recorded();
    assert!(absent_reqs.iter().any(|r| {
        r.method == "POST" && r.path == "/containers/oldcid123456/rename?name=strmflow"
    }));
    assert!(absent_reqs
        .iter()
        .any(|r| r.method == "POST" && r.path == "/containers/oldcid123456/start"));
}

#[tokio::test]
async fn test_helper_recovered_rollback_does_not_retrigger_on_failure_cutover_loop() {
    #[derive(Clone)]
    struct StatefulContainer {
        name: String,
        running: bool,
    }

    // Case A: verified rollback on initial run exits 0 so Docker on-failure:3 does not retry.
    let state_a = Arc::new(Mutex::new(StatefulContainer {
        name: "/strmflow".to_string(),
        running: true,
    }));
    let state_a_srv = Arc::clone(&state_a);
    let server_a = MockDockerServer::start(Arc::new(move |req| {
        let mut st = state_a_srv.lock().unwrap();
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/oldcid123456/json") => {
                let mut inspect = multi_network_inspect(st.running);
                inspect["Name"] = json!(st.name);
                (200, serde_json::to_vec(&inspect).unwrap())
            }
            ("POST", "/containers/oldcid123456/stop?t=25") => {
                st.running = false;
                (204, Vec::new())
            }
            ("POST", p)
                if p.starts_with("/containers/oldcid123456/rename?name=strmflow%2Drollback%2D") =>
            {
                let suffix = p
                    .strip_prefix("/containers/oldcid123456/rename?name=strmflow%2Drollback%2D")
                    .unwrap();
                st.name = format!("/strmflow-rollback-{}", suffix);
                (204, Vec::new())
            }
            ("POST", "/containers/create?name=strmflow") => (
                201,
                serde_json::to_vec(&json!({ "Id": "badnewcid_loop" })).unwrap(),
            ),
            ("POST", "/networks/alpha%5Fnet/connect")
            | ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
            ("POST", "/containers/badnewcid%5Floop/start") => (204, Vec::new()),
            ("GET", "/containers/badnewcid%5Floop/json") => (
                200,
                serde_json::to_vec(&json!({
                    "State": { "Running": true, "Health": { "Status": "unhealthy" } }
                }))
                .unwrap(),
            ),
            ("DELETE", "/containers/badnewcid%5Floop?force=true") => (204, Vec::new()),
            ("POST", "/containers/oldcid123456/rename?name=strmflow") => {
                st.name = "/strmflow".to_string();
                (204, Vec::new())
            }
            ("POST", "/containers/oldcid123456/start") => {
                st.running = true;
                (204, Vec::new())
            }
            other => panic!("unexpected stateful request in Case A: {:?}", other),
        }
    }))
    .await;

    let mut runs_a = 0usize;
    for _ in 0..=docker::HELPER_RESTART_MAX_RETRIES {
        runs_a += 1;
        let res = docker::run_docker_self_update_helper_with_timings(
            &server_a.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await;
        if docker::HelperOutcome::process_exit_code(&res) == 0 {
            assert!(matches!(
                res.unwrap(),
                docker::HelperOutcome::RecoveredRollback(_)
            ));
            break;
        }
    }
    assert_eq!(
        runs_a, 1,
        "verified rollback must exit 0 and never re-trigger on-failure retries"
    );
    let stop_count_a = server_a
        .recorded()
        .iter()
        .filter(|r| r.method == "POST" && r.path == "/containers/oldcid123456/stop?t=25")
        .count();
    assert_eq!(
        stop_count_a, 1,
        "original container must only be stopped once"
    );
    assert_eq!(state_a.lock().unwrap().name, "/strmflow");
    assert!(state_a.lock().unwrap().running);
}

#[tokio::test]
async fn test_helper_failed_rollback_retries_and_reconciles_on_reentry() {
    #[derive(Clone)]
    struct StatefulContainer {
        name: String,
        running: bool,
        fail_first_rollback_rename: bool,
    }

    // Failed rollback exits 1 so Docker on-failure retries and reconciles -rollback-<uuid>.
    let state_b = Arc::new(Mutex::new(StatefulContainer {
        name: "/strmflow".to_string(),
        running: true,
        fail_first_rollback_rename: true,
    }));
    let state_b_srv = Arc::clone(&state_b);
    let server_b = MockDockerServer::start(Arc::new(move |req| {
        let mut st = state_b_srv.lock().unwrap();
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/oldcid123456/json") => {
                let mut inspect = multi_network_inspect(st.running);
                inspect["Name"] = json!(st.name);
                (200, serde_json::to_vec(&inspect).unwrap())
            }
            ("POST", "/containers/oldcid123456/stop?t=25") => {
                st.running = false;
                (204, Vec::new())
            }
            ("POST", p)
                if p.starts_with("/containers/oldcid123456/rename?name=strmflow%2Drollback%2D") =>
            {
                let suffix = p
                    .strip_prefix("/containers/oldcid123456/rename?name=strmflow%2Drollback%2D")
                    .unwrap();
                st.name = format!("/strmflow-rollback-{}", suffix);
                (204, Vec::new())
            }
            ("POST", "/containers/create?name=strmflow") => (500, b"create failed".to_vec()),
            ("GET", "/containers/strmflow/json") => (404, b"no such container".to_vec()),
            ("POST", "/containers/oldcid123456/rename?name=strmflow") => {
                if st.fail_first_rollback_rename {
                    st.fail_first_rollback_rename = false;
                    (500, b"transient daemon rename error".to_vec())
                } else {
                    st.name = "/strmflow".to_string();
                    (204, Vec::new())
                }
            }
            ("POST", "/containers/oldcid123456/start") => {
                st.running = true;
                (204, Vec::new())
            }
            other => panic!("unexpected stateful request in Case B: {:?}", other),
        }
    }))
    .await;

    let mut runs_b = 0usize;
    for _ in 0..=docker::HELPER_RESTART_MAX_RETRIES {
        runs_b += 1;
        let res = docker::run_docker_self_update_helper_with_timings(
            &server_b.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await;
        if docker::HelperOutcome::process_exit_code(&res) == 0 {
            assert!(matches!(
                res.unwrap(),
                docker::HelperOutcome::RecoveredRollback(_)
            ));
            break;
        }
    }
    assert_eq!(
        runs_b, 2,
        "failed rollback must exit 1, retry once, reconcile -rollback-<uuid>, and exit 0"
    );
    let stop_count_b = server_b
        .recorded()
        .iter()
        .filter(|r| r.method == "POST" && r.path == "/containers/oldcid123456/stop?t=25")
        .count();
    assert_eq!(
        stop_count_b, 1,
        "re-entry reconciliation must not re-stop container"
    );
    assert_eq!(state_b.lock().unwrap().name, "/strmflow");
    assert!(state_b.lock().unwrap().running);
}

#[tokio::test]
async fn test_helper_reentry_reconcile_error_modes_and_same_id_recovery() {
    let rb_name = "/strmflow-rollback-0123456789abcdef0123456789abcdef";

    // Inspecting the original container name returns 500 -> must fail.
    let server_500 = MockDockerServer::start(Arc::new(move |req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/oldcid123456/json") => (
                200,
                serde_json::to_vec(&json!({
                    "Id": "oldcid1234567890",
                    "Name": rb_name,
                    "State": { "Running": false }
                }))
                .unwrap(),
            ),
            ("GET", "/containers/strmflow/json") => (500, b"daemon error".to_vec()),
            other => panic!("unexpected request in 500 reconcile case: {:?}", other),
        }
    }))
    .await;

    let err = docker::run_docker_self_update_helper_with_timings(
        &server_500.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await
    .expect_err("500 while inspecting original container name on re-entry must fail");
    assert!(err.to_string().contains("HTTP 500"));

    // Inspecting the original container name returns 200 without Id -> must fail.
    let server_no_id = MockDockerServer::start(Arc::new(move |req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/oldcid123456/json") => (
                200,
                serde_json::to_vec(&json!({
                    "Id": "oldcid1234567890",
                    "Name": rb_name,
                    "State": { "Running": false }
                }))
                .unwrap(),
            ),
            ("GET", "/containers/strmflow/json") => (
                200,
                serde_json::to_vec(&json!({ "Name": "/strmflow" })).unwrap(),
            ),
            other => panic!(
                "unexpected request in missing-Id reconcile case: {:?}",
                other
            ),
        }
    }))
    .await;

    let err = docker::run_docker_self_update_helper_with_timings(
        &server_no_id.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await
    .expect_err("missing Id in original container inspect JSON must fail");
    assert!(err.to_string().contains("缺少 Id"));

    // Original container already holds the original name -> restart and return RecoveredRollback.
    let server_same_id = MockDockerServer::start(Arc::new(move |req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/oldcid123456/json") => (
                200,
                serde_json::to_vec(&json!({
                    "Id": "oldcid1234567890",
                    "Name": rb_name,
                    "State": { "Running": false }
                }))
                .unwrap(),
            ),
            ("GET", "/containers/strmflow/json") => (
                200,
                serde_json::to_vec(&json!({
                    "Id": "oldcid1234567890",
                    "Name": "/strmflow"
                }))
                .unwrap(),
            ),
            ("POST", "/containers/oldcid123456/start") => (304, Vec::new()),
            other => panic!("unexpected request in same-id reconcile case: {:?}", other),
        }
    }))
    .await;

    let outcome = docker::run_docker_self_update_helper_with_timings(
        &server_same_id.socket_str(),
        "oldcid123456",
        "ghcr.io/ringopipe/strmflow:latest",
        fast_timings(),
    )
    .await
    .expect("same-id reconcile should restart original container and succeed");
    assert!(matches!(
        outcome,
        docker::HelperOutcome::RecoveredRollback(_)
    ));
}
