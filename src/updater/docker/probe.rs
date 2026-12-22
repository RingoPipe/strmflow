use super::detect::{cgroup_indicates_container, is_container_environment_from_signals};
use super::payload::resolve_host_socket_path;
use super::socket::docker_request;
use super::DockerRuntimeInfo;
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

fn extract_container_id_from_text(text: &str) -> Option<String> {
    for line in text.lines() {
        for marker in ["/docker/containers/", "/docker-", "/docker/"] {
            if let Some(idx) = line.find(marker) {
                let rest = &line[idx + marker.len()..];
                let cand: String = rest.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
                if cand.len() >= 12 {
                    return Some(cand);
                }
            }
        }
    }
    None
}

fn candidate_self_container_ids() -> Vec<String> {
    let mut out = Vec::new();
    let mut push_unique = |id: String| {
        let trimmed = id.trim().to_string();
        if !trimmed.is_empty() && !out.contains(&trimmed) {
            out.push(trimmed);
        }
    };
    if let Ok(mountinfo) = std::fs::read_to_string("/proc/self/mountinfo") {
        if let Some(id) = extract_container_id_from_text(&mountinfo) {
            push_unique(id);
        }
    }
    if let Ok(cgroup) = std::fs::read_to_string("/proc/self/cgroup") {
        if let Some(id) = extract_container_id_from_text(&cgroup) {
            push_unique(id);
        }
    }
    if let Ok(hostname) = std::env::var("HOSTNAME") {
        push_unique(hostname);
    }
    if let Ok(etc_hostname) = std::fs::read_to_string("/etc/hostname") {
        push_unique(etc_hostname);
    }
    out
}

pub fn is_running_in_docker() -> bool {
    let docker_socket_env = std::env::var("STRMFLOW_DOCKER_SOCKET").ok();
    if docker_socket_env
        .as_deref()
        .is_some_and(|v| !v.trim().is_empty())
    {
        return true;
    }
    let dockerenv_exists = Path::new("/.dockerenv").exists();
    let containerenv_exists = Path::new("/run/.containerenv").exists();
    if dockerenv_exists || containerenv_exists {
        return true;
    }
    let cgroup_content = std::fs::read_to_string("/proc/1/cgroup")
        .ok()
        .filter(|c| cgroup_indicates_container(c))
        .or_else(|| std::fs::read_to_string("/proc/self/cgroup").ok());
    if cgroup_content
        .as_deref()
        .is_some_and(cgroup_indicates_container)
    {
        return true;
    }
    let mountinfo_content = std::fs::read_to_string("/proc/self/mountinfo").ok();
    is_container_environment_from_signals(
        dockerenv_exists,
        containerenv_exists,
        cgroup_content.as_deref(),
        mountinfo_content.as_deref(),
        docker_socket_env.as_deref(),
    )
}

pub async fn probe_docker_runtime(socket_path: &str) -> Option<DockerRuntimeInfo> {
    if !Path::new(socket_path).exists() {
        return None;
    }
    let (ping_status, ping_body) = match docker_request(
        socket_path,
        "GET",
        "/_ping",
        None,
        Duration::from_secs(3),
    )
    .await
    {
        Ok(resp) => resp,
        Err(err) => {
            tracing::warn!(
                component = "docker_updater",
                stage = "probe_ping",
                socket_path = %socket_path,
                error = %err,
                "Docker socket exists but GET /_ping failed; Docker self-update will be unavailable"
            );
            return None;
        }
    };
    if ping_status != 200 {
        tracing::warn!(
            component = "docker_updater",
            stage = "probe_ping",
            socket_path = %socket_path,
            status = ping_status,
            body = %String::from_utf8_lossy(&ping_body).trim(),
            "Docker socket GET /_ping returned non-200 status; Docker self-update will be unavailable"
        );
        return None;
    }
    for cand in candidate_self_container_ids() {
        let encoded =
            percent_encoding::utf8_percent_encode(&cand, percent_encoding::NON_ALPHANUMERIC);
        let path = format!("/containers/{}/json", encoded);
        let Ok((status, body)) =
            docker_request(socket_path, "GET", &path, None, Duration::from_secs(5)).await
        else {
            continue;
        };
        if status != 200 {
            continue;
        }
        let Ok(inspect) = serde_json::from_slice::<Value>(&body) else {
            continue;
        };
        let container_id = inspect
            .get("Id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let container_name = inspect
            .get("Name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim_start_matches('/')
            .to_string();
        let current_image = inspect
            .pointer("/Config/Image")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let current_image_id = inspect
            .get("Image")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let compose_project = inspect
            .pointer("/Config/Labels/com.docker.compose.project")
            .and_then(Value::as_str)
            .map(str::to_string);
        let host_socket_path = resolve_host_socket_path(&inspect, socket_path);
        if !container_id.is_empty() {
            return Some(DockerRuntimeInfo {
                container_id,
                container_name,
                current_image,
                current_image_id,
                host_socket_path,
                compose_project,
            });
        }
    }
    None
}

#[cfg(all(unix, test))]
mod probe_runtime_tests {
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
}
