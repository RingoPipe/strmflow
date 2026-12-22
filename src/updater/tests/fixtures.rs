use super::super::*;
use axum::{routing::get, Json, Router};

pub(super) async fn spawn_mock_github_api(stable_body: Value, dev_body: Value) -> String {
    let app = Router::new()
        .route(
            "/repos/RingoPipe/strmflow/releases/latest",
            get(move || {
                let body = stable_body.clone();
                async move { Json(body) }
            }),
        )
        .route(
            "/repos/RingoPipe/strmflow/commits/dev",
            get(move || {
                let body = dev_body.clone();
                async move { Json(body) }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{}", addr)
}

pub(super) fn sample_docker_runtime(current_image: &str) -> docker::DockerRuntimeInfo {
    docker::DockerRuntimeInfo {
        container_id: "cid-test-001".to_string(),
        container_name: "strmflow".to_string(),
        current_image: current_image.to_string(),
        current_image_id: "sha256:current0001".to_string(),
        host_socket_path: "/var/run/docker.sock".to_string(),
        compose_project: Some("strmflow".to_string()),
    }
}

#[cfg(unix)]
pub(super) mod docker_mock {
    use super::super::super::*;
    use serde_json::json;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UnixListener;

    #[derive(Debug, Clone)]
    pub(crate) struct RecordedRequest {
        pub(crate) method: String,
        pub(crate) path: String,
        pub(crate) headers: Vec<(String, String)>,
        pub(crate) body: Vec<u8>,
    }

    pub(crate) type MockHandler = Arc<dyn Fn(&RecordedRequest) -> (u16, Vec<u8>) + Send + Sync>;

    pub(crate) struct MockDockerServer {
        pub(crate) socket_path: PathBuf,
        pub(crate) requests: Arc<Mutex<Vec<RecordedRequest>>>,
        handle: tokio::task::JoinHandle<()>,
        _temp_dir: tempfile::TempDir,
    }

    impl Drop for MockDockerServer {
        fn drop(&mut self) {
            self.handle.abort();
        }
    }

    impl MockDockerServer {
        pub(crate) async fn start(handler: MockHandler) -> Self {
            let temp_dir = tempfile::tempdir().expect("create tempdir for mock docker socket");
            let socket_path = temp_dir.path().join("docker.sock");
            let listener = UnixListener::bind(&socket_path).expect("bind mock unix socket");
            let requests = Arc::new(Mutex::new(Vec::new()));
            let reqs_clone = Arc::clone(&requests);

            let handle = tokio::spawn(async move {
                while let Ok((mut stream, _)) = listener.accept().await {
                    let handler = Arc::clone(&handler);
                    let reqs = Arc::clone(&reqs_clone);
                    tokio::spawn(async move {
                        let mut buf = Vec::new();
                        let mut chunk = [0u8; 4096];
                        let mut header_end = None;
                        let mut content_length = 0usize;

                        loop {
                            let Ok(n) = stream.read(&mut chunk).await else {
                                return;
                            };
                            if n == 0 {
                                break;
                            }
                            buf.extend_from_slice(&chunk[..n]);
                            if header_end.is_none() {
                                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                    header_end = Some(pos);
                                    let hdr = String::from_utf8_lossy(&buf[..pos]);
                                    for line in hdr.lines().skip(1) {
                                        if let Some((k, v)) = line.split_once(':') {
                                            if k.trim().eq_ignore_ascii_case("content-length") {
                                                content_length =
                                                    v.trim().parse::<usize>().unwrap_or(0);
                                            }
                                        }
                                    }
                                }
                            }
                            if let Some(pos) = header_end {
                                if buf.len() >= pos + 4 + content_length {
                                    break;
                                }
                            }
                        }

                        let Some(pos) = header_end else {
                            return;
                        };
                        let hdr = String::from_utf8_lossy(&buf[..pos]);
                        let mut hdr_lines = hdr.lines();
                        let mut first_line = hdr_lines.next().unwrap_or("").split_whitespace();
                        let method = first_line.next().unwrap_or("").to_string();
                        let path = first_line.next().unwrap_or("").to_string();
                        let headers: Vec<(String, String)> = hdr_lines
                            .filter_map(|line| {
                                line.split_once(':').map(|(k, v)| {
                                    (k.trim().to_ascii_lowercase(), v.trim().to_string())
                                })
                            })
                            .collect();
                        let body = buf[pos + 4..].to_vec();

                        let recorded = RecordedRequest {
                            method,
                            path,
                            headers,
                            body,
                        };
                        let (status, resp_body) = handler(&recorded);
                        reqs.lock().expect("lock recorded requests").push(recorded);

                        let reason = match status {
                            200 => "OK",
                            201 => "Created",
                            204 => "No Content",
                            304 => "Not Modified",
                            404 => "Not Found",
                            _ => "Internal Server Error",
                        };
                        let resp_head = if status == 204 || status == 304 {
                            format!(
                                "HTTP/1.1 {} {}\r\nConnection: close\r\n\r\n",
                                status, reason
                            )
                        } else {
                            format!(
                                "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                status,
                                reason,
                                resp_body.len()
                            )
                        };
                        let _ = stream.write_all(resp_head.as_bytes()).await;
                        if status != 204 && status != 304 && !resp_body.is_empty() {
                            let _ = stream.write_all(&resp_body).await;
                        }
                        let _ = stream.shutdown().await;
                    });
                }
            });

            Self {
                socket_path,
                requests,
                handle,
                _temp_dir: temp_dir,
            }
        }

        pub(crate) fn socket_str(&self) -> String {
            self.socket_path.to_string_lossy().to_string()
        }

        pub(crate) fn recorded(&self) -> Vec<RecordedRequest> {
            self.requests.lock().expect("lock recorded").clone()
        }
    }

    pub(crate) fn fast_timings() -> docker::HelperTimings {
        docker::HelperTimings {
            pre_stop_delay: Duration::ZERO,
            health_poll_interval: Duration::ZERO,
            health_max_attempts: 3,
            no_healthcheck_consecutive_checks: 3,
            stop_inspect_timeout: Duration::from_secs(5),
            create_timeout: Duration::from_secs(5),
        }
    }

    pub(crate) fn multi_network_inspect(running: bool) -> Value {
        json!({
            "Id": "oldcid123456",
            "Name": "/strmflow",
            "State": { "Running": running },
            "Config": {
                "Hostname": "oldcid1234",
                "Image": "ghcr.io/ringopipe/strmflow:0.2.0"
            },
            "HostConfig": {
                "NetworkMode": "primary_net"
            },
            "NetworkSettings": {
                "Networks": {
                    "alpha_net": {
                        "IPAMConfig": { "IPv4Address": "172.30.0.10" },
                        "Aliases": ["strmflow-alpha", "oldcid1234"]
                    },
                    "primary_net": {
                        "IPAMConfig": { "IPv4Address": "172.28.0.6" },
                        "Aliases": ["strmflow", "oldcid1234"]
                    },
                    "zeta_net": {
                        "Aliases": ["strmflow-zeta"]
                    }
                }
            }
        })
    }

    pub(crate) async fn spawn_raw_socket_server(
        responses: Vec<Vec<Vec<u8>>>,
    ) -> (tempfile::TempDir, String, tokio::task::JoinHandle<()>) {
        let temp_dir = tempfile::tempdir().expect("create tempdir for raw unix socket");
        let socket_path = temp_dir.path().join("raw-docker.sock");
        let listener = UnixListener::bind(&socket_path).expect("bind raw unix socket");
        let sock_str = socket_path.to_string_lossy().to_string();
        let handle = tokio::spawn(async move {
            for fragments in responses {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut req_buf = [0u8; 2048];
                let _ = stream.read(&mut req_buf).await;
                for frag in fragments {
                    if stream.write_all(&frag).await.is_err() {
                        break;
                    }
                    let _ = stream.flush().await;
                    tokio::task::yield_now().await;
                }
                let _ = stream.shutdown().await;
            }
        });
        (temp_dir, sock_str, handle)
    }

    #[derive(Clone)]
    pub(crate) struct TestLogWriter(pub(crate) Arc<Mutex<Vec<u8>>>);

    pub(crate) struct TestLogGuard(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for TestLogGuard {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for TestLogWriter {
        type Writer = TestLogGuard;

        fn make_writer(&'a self) -> Self::Writer {
            TestLogGuard(Arc::clone(&self.0))
        }
    }
}
