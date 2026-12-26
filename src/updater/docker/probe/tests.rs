use super::*;
use std::io::Write;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixListener;
use tracing::Dispatch;
use tracing_subscriber::fmt::MakeWriter;

#[derive(Clone, Default)]
struct SharedLogBuffer(Arc<Mutex<Vec<u8>>>);

struct BufferWriter(Arc<Mutex<Vec<u8>>>);

impl Write for BufferWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for SharedLogBuffer {
    type Writer = BufferWriter;

    fn make_writer(&'a self) -> Self::Writer {
        BufferWriter(self.0.clone())
    }
}

impl SharedLogBuffer {
    fn contents(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

#[tokio::test]
async fn probe_docker_runtime_missing_socket_returns_none_silently() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.sock");
    let missing_str = missing.to_string_lossy().into_owned();

    let buf = SharedLogBuffer::default();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(tracing::Level::WARN)
        .with_writer(buf.clone())
        .finish();
    let dispatch = Dispatch::new(subscriber);
    let _guard = tracing::dispatcher::set_default(&dispatch);

    let result = probe_docker_runtime(&missing_str).await;

    assert!(result.is_none());
    assert!(
        buf.contents().is_empty(),
        "missing socket should not log a warning, got: {}",
        buf.contents()
    );
}

#[tokio::test]
async fn probe_docker_runtime_logs_warning_when_ping_connect_fails() {
    let dir = tempfile::tempdir().unwrap();
    let bad_socket = dir.path().join("not-a-socket.sock");
    std::fs::write(&bad_socket, b"").unwrap();
    let bad_socket_str = bad_socket.to_string_lossy().into_owned();

    let buf = SharedLogBuffer::default();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(tracing::Level::WARN)
        .with_writer(buf.clone())
        .finish();
    let dispatch = Dispatch::new(subscriber);
    let _guard = tracing::dispatcher::set_default(&dispatch);

    let result = probe_docker_runtime(&bad_socket_str).await;

    assert!(result.is_none());
    let logs = buf.contents();
    assert!(
        logs.contains("WARN"),
        "expected WARN log on ping error, got: {}",
        logs
    );
    assert!(
        logs.contains(&bad_socket_str),
        "expected socket_path in warning log, got: {}",
        logs
    );
    assert!(
        logs.contains("error="),
        "expected underlying error field in warning log, got: {}",
        logs
    );
}

#[tokio::test]
async fn probe_docker_runtime_logs_warning_when_ping_returns_non_200() {
    let dir = tempfile::tempdir().unwrap();
    let sock_path = dir.path().join("docker.sock");
    let sock_str = sock_path.to_string_lossy().into_owned();

    let listener = UnixListener::bind(&sock_path).unwrap();
    let server = tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let mut req_buf = [0u8; 512];
            let _ = stream.read(&mut req_buf).await;
            let _ = stream
                .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 9\r\n\r\nforbidden")
                .await;
            let _ = stream.shutdown().await;
        }
    });

    let buf = SharedLogBuffer::default();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(tracing::Level::WARN)
        .with_writer(buf.clone())
        .finish();
    let dispatch = Dispatch::new(subscriber);
    let _guard = tracing::dispatcher::set_default(&dispatch);

    let result = probe_docker_runtime(&sock_str).await;
    let _ = server.await;

    assert!(result.is_none());
    let logs = buf.contents();
    assert!(
        logs.contains("WARN"),
        "expected WARN log on non-200 ping, got: {}",
        logs
    );
    assert!(
        logs.contains(&sock_str),
        "expected socket_path in warning log, got: {}",
        logs
    );
    assert!(
        logs.contains("status=403"),
        "expected status=403 in warning log, got: {}",
        logs
    );
}

#[test]
fn extract_container_id_from_text_handles_all_markers_and_rejects_short_ids() {
    use super::container_id::extract_container_id_from_text;

    let mountinfo = "123 45 0:1 /docker/containers/0123456789abcdef0123456789abcdef/resolv.conf /etc/resolv.conf rw";
    assert_eq!(
        extract_container_id_from_text(mountinfo).as_deref(),
        Some("0123456789abcdef0123456789abcdef")
    );

    let systemd_cgroup = "0::/system.slice/docker-deadbeef1234567890abcdef.scope\n";
    assert_eq!(
        extract_container_id_from_text(systemd_cgroup).as_deref(),
        Some("deadbeef1234567890abcdef")
    );

    let legacy_cgroup = "12:memory:/docker/abcdef123456\n";
    assert_eq!(
        extract_container_id_from_text(legacy_cgroup).as_deref(),
        Some("abcdef123456")
    );

    let too_short = "12:memory:/docker/abcdef12345\n";
    assert_eq!(extract_container_id_from_text(too_short), None);
    assert_eq!(
        extract_container_id_from_text("0::/user.slice/session-1.scope"),
        None
    );
}

#[test]
fn parse_runtime_info_validates_id_and_extracts_fields() {
    use super::runtime::parse_runtime_info;
    use serde_json::json;

    assert!(parse_runtime_info(&json!({}), "/var/run/docker.sock").is_none());
    assert!(parse_runtime_info(&json!({ "Id": "" }), "/var/run/docker.sock").is_none());

    let inspect = json!({
        "Id": "cid1234567890abcdef",
        "Name": "/strmflow-app",
        "Image": "sha256:imgdigest123",
        "Config": {
            "Image": "ghcr.io/ringopipe/strmflow:latest",
            "Labels": {
                "com.docker.compose.project": "my-stack"
            }
        },
        "Mounts": [
            {
                "Source": "/run/user/1000/docker.sock",
                "Destination": "/var/run/docker.sock"
            }
        ]
    });
    let info = parse_runtime_info(&inspect, "/var/run/docker.sock")
        .expect("valid inspect payload must produce DockerRuntimeInfo");
    assert_eq!(info.container_id, "cid1234567890abcdef");
    assert_eq!(info.container_name, "strmflow-app");
    assert_eq!(info.current_image, "ghcr.io/ringopipe/strmflow:latest");
    assert_eq!(info.current_image_id, "sha256:imgdigest123");
    assert_eq!(info.compose_project.as_deref(), Some("my-stack"));
    assert_eq!(info.host_socket_path, "/run/user/1000/docker.sock");
}
