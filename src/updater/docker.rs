#[cfg(any(unix, test))]
use anyhow::Context;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

pub const DEFAULT_DOCKER_SOCKET_PATH: &str = "/var/run/docker.sock";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DockerSelfUpdateOutcome {
    AlreadyCurrentImage,
    Started(String),
}

#[derive(Debug, Clone)]
pub struct DockerRuntimeInfo {
    pub container_id: String,
    pub container_name: String,
    pub current_image: String,
    pub current_image_id: String,
    pub host_socket_path: String,
    pub compose_project: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SecondaryNetworkAttachment {
    pub network_name: String,
    pub endpoint_config: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecreateContainerPlan {
    pub container_name: String,
    pub create_payload: Value,
    pub secondary_networks: Vec<SecondaryNetworkAttachment>,
}

#[cfg(any(unix, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FramingState {
    Incomplete,
    Complete,
    Invalid,
}

#[cfg(unix)]
pub(crate) const MAX_DOCKER_CONTROL_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
#[cfg(unix)]
pub(crate) const MAX_DOCKER_PULL_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

#[cfg(any(unix, test))]
fn find_crlf(slice: &[u8]) -> Option<usize> {
    slice.windows(2).position(|w| w == b"\r\n")
}

#[cfg(any(unix, test))]
fn parse_chunk_size(line: &[u8]) -> Result<usize> {
    let text = std::str::from_utf8(line).context("invalid UTF-8 in HTTP chunk size")?;
    let size_token = text.split(';').next().unwrap_or("").trim();
    if size_token.is_empty() || !size_token.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("invalid hex chunk size '{}'", size_token);
    }
    usize::from_str_radix(size_token, 16)
        .with_context(|| format!("invalid hex chunk size '{}'", size_token))
}

#[cfg(any(unix, test))]
fn check_chunked_trailers(rest: &[u8]) -> FramingState {
    if rest.is_empty() {
        return FramingState::Incomplete;
    }
    if rest.starts_with(b"\r\n") {
        return FramingState::Complete;
    }
    let mut pos = 0usize;
    while pos < rest.len() {
        let Some(rel_end) = find_crlf(&rest[pos..]) else {
            return FramingState::Incomplete;
        };
        if rel_end == 0 {
            return FramingState::Complete;
        }
        let line = &rest[pos..pos + rel_end];
        let Ok(line_str) = std::str::from_utf8(line) else {
            return FramingState::Invalid;
        };
        let Some((name, _)) = line_str.split_once(':') else {
            return FramingState::Invalid;
        };
        if name.trim().is_empty() {
            return FramingState::Invalid;
        }
        let Some(next_pos) = pos.checked_add(rel_end).and_then(|v| v.checked_add(2)) else {
            return FramingState::Invalid;
        };
        pos = next_pos;
    }
    FramingState::Incomplete
}

/// Decodes an HTTP/1.1 `Transfer-Encoding: chunked` body into raw bytes.
#[cfg(any(unix, test))]
pub(crate) fn decode_chunked_body(raw: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < raw.len() {
        let Some(rel_end) = find_crlf(&raw[pos..]) else {
            bail!("unterminated HTTP chunked body");
        };
        let chunk_len = parse_chunk_size(&raw[pos..pos + rel_end])?;
        let data_start = pos
            .checked_add(rel_end)
            .and_then(|v| v.checked_add(2))
            .ok_or_else(|| anyhow!("HTTP chunk offset overflow"))?;
        if chunk_len == 0 {
            return match check_chunked_trailers(&raw[data_start..]) {
                FramingState::Complete => Ok(out),
                FramingState::Incomplete => bail!("unterminated HTTP chunked trailer"),
                FramingState::Invalid => bail!("malformed HTTP chunked trailer"),
            };
        }
        let data_end = data_start
            .checked_add(chunk_len)
            .ok_or_else(|| anyhow!("HTTP chunk length overflow"))?;
        let next_pos = data_end
            .checked_add(2)
            .ok_or_else(|| anyhow!("HTTP chunk offset overflow"))?;
        if next_pos > raw.len() {
            bail!("truncated HTTP chunked body");
        }
        if &raw[data_end..next_pos] != b"\r\n" {
            bail!("malformed HTTP chunk terminator");
        }
        out.extend_from_slice(&raw[data_start..data_end]);
        pos = next_pos;
    }
    bail!("unterminated HTTP chunked body")
}

#[cfg(any(unix, test))]
pub(crate) fn is_chunked_body_complete(raw: &[u8]) -> FramingState {
    let mut pos = 0usize;
    while pos < raw.len() {
        let Some(rel_end) = find_crlf(&raw[pos..]) else {
            return FramingState::Incomplete;
        };
        let Ok(chunk_len) = parse_chunk_size(&raw[pos..pos + rel_end]) else {
            return FramingState::Invalid;
        };
        let Some(data_start) = pos.checked_add(rel_end).and_then(|v| v.checked_add(2)) else {
            return FramingState::Invalid;
        };
        if chunk_len == 0 {
            return check_chunked_trailers(&raw[data_start..]);
        }
        let Some(data_end) = data_start.checked_add(chunk_len) else {
            return FramingState::Invalid;
        };
        let Some(next_pos) = data_end.checked_add(2) else {
            return FramingState::Invalid;
        };
        if next_pos > raw.len() {
            if raw.get(data_end).is_some_and(|&b| b != b'\r') {
                return FramingState::Invalid;
            }
            return FramingState::Incomplete;
        }
        if &raw[data_end..next_pos] != b"\r\n" {
            return FramingState::Invalid;
        }
        pos = next_pos;
    }
    FramingState::Incomplete
}

#[cfg(any(unix, test))]
struct ParsedHttpHead<'a> {
    status: u16,
    content_length: Option<usize>,
    is_chunked: bool,
    body: &'a [u8],
}

#[cfg(any(unix, test))]
enum HeadParseOutcome<'a> {
    Incomplete,
    Invalid(anyhow::Error),
    Ready(ParsedHttpHead<'a>),
}

#[cfg(any(unix, test))]
fn parse_final_http_head(raw: &[u8]) -> HeadParseOutcome<'_> {
    let mut offset = 0usize;
    loop {
        let Some(rel_end) = raw[offset..].windows(4).position(|w| w == b"\r\n\r\n") else {
            return HeadParseOutcome::Incomplete;
        };
        let Some(header_end) = offset.checked_add(rel_end) else {
            return HeadParseOutcome::Invalid(anyhow!("HTTP header offset overflow"));
        };
        let Some(next_offset) = header_end.checked_add(4) else {
            return HeadParseOutcome::Invalid(anyhow!("HTTP header offset overflow"));
        };
        let header_text = match std::str::from_utf8(&raw[offset..header_end]) {
            Ok(s) => s,
            Err(err) => {
                return HeadParseOutcome::Invalid(
                    anyhow!(err).context("invalid UTF-8 in Docker HTTP response"),
                );
            }
        };
        let mut lines = header_text.split("\r\n");
        let Some(status_line) = lines.next() else {
            return HeadParseOutcome::Invalid(anyhow!(
                "missing HTTP status line from Docker Engine"
            ));
        };
        let mut status_parts = status_line.split_whitespace();
        let version = status_parts.next().unwrap_or("");
        let Some(status_str) = status_parts.next() else {
            return HeadParseOutcome::Invalid(anyhow!(
                "missing HTTP status code in '{}'",
                status_line
            ));
        };
        if !version.starts_with("HTTP/") {
            return HeadParseOutcome::Invalid(anyhow!(
                "invalid HTTP version in status line '{}'",
                status_line
            ));
        }
        let status: u16 = match status_str.parse() {
            Ok(code) => code,
            Err(err) => {
                return HeadParseOutcome::Invalid(
                    anyhow!(err).context(format!("invalid HTTP status code in '{}'", status_line)),
                );
            }
        };

        // Strip leading 1xx interim header blocks (e.g. 100 Continue) before evaluating the final response.
        if (100..200).contains(&status) {
            offset = next_offset;
            continue;
        }

        let mut content_length: Option<usize> = None;
        let mut is_chunked = false;
        for line in lines {
            if line.is_empty() {
                continue;
            }
            if let Some((k, v)) = line.split_once(':') {
                let name = k.trim();
                let val = v.trim();
                if name.eq_ignore_ascii_case("content-length") {
                    if val.is_empty() || !val.bytes().all(|b| b.is_ascii_digit()) {
                        return HeadParseOutcome::Invalid(anyhow!(
                            "invalid Content-Length header '{}'",
                            val
                        ));
                    }
                    let parsed = match val.parse::<usize>() {
                        Ok(len) => len,
                        Err(err) => {
                            return HeadParseOutcome::Invalid(
                                anyhow!(err)
                                    .context(format!("invalid Content-Length header '{}'", val)),
                            );
                        }
                    };
                    if let Some(prev) = content_length {
                        if prev != parsed {
                            return HeadParseOutcome::Invalid(anyhow!(
                                "conflicting Content-Length headers ({} vs {})",
                                prev,
                                parsed
                            ));
                        }
                    }
                    content_length = Some(parsed);
                } else if name.eq_ignore_ascii_case("transfer-encoding")
                    && val.to_ascii_lowercase().contains("chunked")
                {
                    is_chunked = true;
                }
            }
        }

        return HeadParseOutcome::Ready(ParsedHttpHead {
            status,
            content_length,
            is_chunked,
            body: &raw[next_offset..],
        });
    }
}

/// Evaluates HTTP/1.1 response framing state so the socket reader can finish as soon as
/// a complete response arrives, fail fast on invalid framing, or keep reading.
#[cfg(any(unix, test))]
pub(crate) fn http_response_is_complete(method: &str, raw: &[u8]) -> FramingState {
    match parse_final_http_head(raw) {
        HeadParseOutcome::Incomplete => FramingState::Incomplete,
        HeadParseOutcome::Invalid(_) => FramingState::Invalid,
        HeadParseOutcome::Ready(head) => {
            if method.eq_ignore_ascii_case("HEAD") || head.status == 204 || head.status == 304 {
                return FramingState::Complete;
            }
            if head.is_chunked {
                return is_chunked_body_complete(head.body);
            }
            if let Some(expected) = head.content_length {
                return if head.body.len() >= expected {
                    FramingState::Complete
                } else {
                    FramingState::Incomplete
                };
            }
            FramingState::Incomplete
        }
    }
}

/// Parses a raw HTTP/1.1 response (status code + body), supporting `HEAD`, `Content-Length`,
/// leading `1xx` interim blocks, and `Transfer-Encoding: chunked`.
#[cfg(any(unix, test))]
pub(crate) fn parse_http_response(method: &str, raw: &[u8]) -> Result<(u16, Vec<u8>)> {
    let head = match parse_final_http_head(raw) {
        HeadParseOutcome::Incomplete => {
            bail!("malformed or incomplete HTTP response from Docker Engine")
        }
        HeadParseOutcome::Invalid(err) => return Err(err),
        HeadParseOutcome::Ready(head) => head,
    };

    if method.eq_ignore_ascii_case("HEAD") || head.status == 204 || head.status == 304 {
        return Ok((head.status, Vec::new()));
    }

    let body = if head.is_chunked {
        decode_chunked_body(head.body)?
    } else if let Some(expected) = head.content_length {
        if head.body.len() < expected {
            bail!(
                "truncated HTTP response body from Docker Engine: expected {} bytes, got {}",
                expected,
                head.body.len()
            );
        }
        head.body[..expected].to_vec()
    } else {
        head.body.to_vec()
    };
    Ok((head.status, body))
}

fn normalize_posix_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let is_abs = trimmed.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for seg in trimmed.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    if is_abs {
        format!("/{}", parts.join("/"))
    } else {
        parts.join("/")
    }
}

/// Resolves the host-side Docker socket path by matching the normalized `socket_path`
/// against `inspect["Mounts"][*]["Destination"]` and returning its `Source`.
/// Falls back to `socket_path` when no matching mount entry exists.
pub fn resolve_host_socket_path(inspect: &Value, socket_path: &str) -> String {
    let normalized_target = normalize_posix_path(socket_path);
    if !normalized_target.is_empty() {
        if let Some(mounts) = inspect.get("Mounts").and_then(Value::as_array) {
            for mount in mounts {
                let dest = mount
                    .get("Destination")
                    .and_then(Value::as_str)
                    .map(normalize_posix_path)
                    .unwrap_or_default();
                if dest == normalized_target {
                    if let Some(source) = mount
                        .get("Source")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        return source.to_string();
                    }
                }
            }
        }
    }
    socket_path.trim().to_string()
}

/// Builds the Docker `POST /containers/create` payload for the self-update helper container.
/// Uses the currently running image ID (falling back to the running image tag) so cross-channel
/// switches and downgrades always execute a helper CLI compatible with the triggering binary.
pub fn build_helper_container_payload(runtime: &DockerRuntimeInfo, target_image: &str) -> Value {
    let helper_image = if !runtime.current_image_id.trim().is_empty() {
        runtime.current_image_id.trim()
    } else if !runtime.current_image.trim().is_empty() {
        runtime.current_image.trim()
    } else {
        target_image
    };
    let host_sock = if !runtime.host_socket_path.trim().is_empty() {
        runtime.host_socket_path.trim()
    } else {
        DEFAULT_DOCKER_SOCKET_PATH
    };
    json!({
        "Image": helper_image,
        "User": "0:0",
        "Entrypoint": ["/usr/local/bin/strmflow"],
        "Cmd": [
            "--docker-self-update",
            "--container-id",
            runtime.container_id,
            "--image",
            target_image
        ],
        "HostConfig": {
            "AutoRemove": true,
            "Binds": [format!("{}:{}", host_sock, DEFAULT_DOCKER_SOCKET_PATH)]
        }
    })
}

fn build_endpoint_config(net_val: &Value, prev_id: &str) -> Value {
    let mut ep = serde_json::Map::new();
    if let Some(ipam) = net_val.get("IPAMConfig").filter(|v| !v.is_null()) {
        ep.insert("IPAMConfig".to_string(), ipam.clone());
    }
    if let Some(aliases) = net_val.get("Aliases").and_then(Value::as_array) {
        let filtered: Vec<Value> = aliases
            .iter()
            .filter(|a| {
                a.as_str()
                    .map(|s| prev_id.is_empty() || !prev_id.starts_with(s))
                    .unwrap_or(true)
            })
            .cloned()
            .collect();
        if !filtered.is_empty() {
            ep.insert("Aliases".to_string(), Value::Array(filtered));
        }
    }
    if let Some(links) = net_val.get("Links").filter(|v| !v.is_null()) {
        ep.insert("Links".to_string(), links.clone());
    }
    Value::Object(ep)
}

/// Builds a structured recreation plan from a `GET /containers/{id}/json` inspect response
/// while swapping `Config.Image` to `new_image`.
///
/// Places at most one primary network in `NetworkingConfig.EndpointsConfig` for compatibility
/// with Docker Engine < 25.0 and >= 25.0, returning remaining networks for staged attachment
/// via `POST /networks/{network}/connect` before starting the replacement container.
pub fn build_recreate_container_plan(
    inspect: &Value,
    new_image: &str,
) -> Result<RecreateContainerPlan> {
    let raw_name = inspect
        .get("Name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_start_matches('/');
    if raw_name.is_empty() {
        bail!("容器 inspect 数据缺少 Name 字段");
    }

    let mut config = inspect
        .get("Config")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| anyhow!("容器 inspect 数据缺少 Config 字段"))?;
    config.insert("Image".to_string(), Value::String(new_image.to_string()));
    // Drop ephemeral hostname only when it equals the previous container's short ID so
    // Docker assigns the new container's ID (unless a custom hostname was explicitly set).
    let prev_id = inspect.get("Id").and_then(Value::as_str).unwrap_or("");
    if let Some(hostname) = config.get("Hostname").and_then(Value::as_str) {
        if !hostname.is_empty() && prev_id.starts_with(hostname) {
            config.remove("Hostname");
        }
    }

    let host_config = inspect
        .get("HostConfig")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let network_mode = host_config
        .get("NetworkMode")
        .and_then(Value::as_str)
        .unwrap_or("default")
        .to_string();

    let mut payload = serde_json::Map::new();
    for (k, v) in config {
        payload.insert(k, v);
    }
    payload.insert("HostConfig".to_string(), host_config);

    let mut secondary_networks = Vec::new();
    let is_special_net = matches!(network_mode.as_str(), "host" | "none")
        || network_mode.starts_with("container:")
        || network_mode.starts_with("service:");
    if !is_special_net {
        if let Some(networks) = inspect
            .pointer("/NetworkSettings/Networks")
            .and_then(Value::as_object)
        {
            let primary_name = if networks.contains_key(&network_mode) {
                Some(network_mode.as_str())
            } else {
                networks.keys().next().map(String::as_str)
            };

            if let Some(primary) = primary_name {
                if let Some(primary_val) = networks.get(primary) {
                    let mut endpoints = serde_json::Map::new();
                    endpoints.insert(
                        primary.to_string(),
                        build_endpoint_config(primary_val, prev_id),
                    );
                    payload.insert(
                        "NetworkingConfig".to_string(),
                        json!({ "EndpointsConfig": endpoints }),
                    );
                }

                for (net_name, net_val) in networks {
                    if net_name.as_str() == primary {
                        continue;
                    }
                    secondary_networks.push(SecondaryNetworkAttachment {
                        network_name: net_name.clone(),
                        endpoint_config: build_endpoint_config(net_val, prev_id),
                    });
                }
            }
        }
    }

    Ok(RecreateContainerPlan {
        container_name: raw_name.to_string(),
        create_payload: Value::Object(payload),
        secondary_networks,
    })
}

/// Builds a Docker `POST /containers/create` JSON body from a `GET /containers/{id}/json`
/// inspect response while swapping `Config.Image` to `new_image`.
pub fn build_recreate_container_payload(
    inspect: &Value,
    new_image: &str,
) -> Result<(String, Value)> {
    let plan = build_recreate_container_plan(inspect, new_image)?;
    Ok((plan.container_name, plan.create_payload))
}

#[cfg(unix)]
mod unix_impl {
    use super::*;
    use std::path::Path;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UnixStream;

    const MAX_HEALTH_POLL_BUDGET: Duration = Duration::from_secs(180);
    const DEFAULT_HEALTH_POLL_INTERVAL: Duration = Duration::from_millis(1500);

    pub async fn docker_request(
        socket_path: &str,
        method: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<(u16, Vec<u8>)> {
        docker_request_with_limit(
            socket_path,
            method,
            path,
            body,
            timeout,
            MAX_DOCKER_CONTROL_RESPONSE_BYTES,
        )
        .await
    }

    pub(crate) async fn docker_request_with_limit(
        socket_path: &str,
        method: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
        max_response_bytes: usize,
    ) -> Result<(u16, Vec<u8>)> {
        tokio::time::timeout(timeout, async {
            let mut stream = UnixStream::connect(socket_path)
                .await
                .with_context(|| format!("无法连接 Docker Socket: {}", socket_path))?;
            let payload_bytes = match body {
                Some(v) => serde_json::to_vec(v)?,
                None => Vec::new(),
            };
            let mut req = format!(
                "{} {} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n",
                method, path
            );
            if body.is_some() {
                req.push_str("Content-Type: application/json\r\n");
                req.push_str(&format!("Content-Length: {}\r\n", payload_bytes.len()));
            } else if method.eq_ignore_ascii_case("POST") {
                req.push_str("Content-Length: 0\r\n");
            }
            req.push_str("\r\n");
            stream.write_all(req.as_bytes()).await?;
            if !payload_bytes.is_empty() {
                stream.write_all(&payload_bytes).await?;
            }
            stream.flush().await?;

            let mut resp_buf = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                let n = stream.read(&mut chunk).await?;
                if n == 0 {
                    if resp_buf.is_empty() {
                        bail!(
                            "Docker Engine 提前关闭连接，未返回 HTTP 响应 ({} {})",
                            method,
                            path
                        );
                    }
                    if http_response_is_complete(method, &resp_buf) == FramingState::Invalid {
                        bail!(
                            "Docker Engine 返回了格式无效的 HTTP 响应 ({} {})",
                            method,
                            path
                        );
                    }
                    break;
                }
                let next_len = resp_buf
                    .len()
                    .checked_add(n)
                    .ok_or_else(|| anyhow!("Docker Engine 响应大小溢出 ({} {})", method, path))?;
                if next_len > max_response_bytes {
                    bail!(
                        "Docker Engine 响应超过最大缓冲限制 {} 字节 ({} {})",
                        max_response_bytes,
                        method,
                        path
                    );
                }
                resp_buf.extend_from_slice(&chunk[..n]);
                match http_response_is_complete(method, &resp_buf) {
                    FramingState::Complete => break,
                    FramingState::Invalid => {
                        bail!(
                            "Docker Engine 返回了格式无效的 HTTP 响应 ({} {})",
                            method,
                            path
                        );
                    }
                    FramingState::Incomplete => {}
                }
            }
            parse_http_response(method, &resp_buf)
        })
        .await
        .map_err(|_| anyhow!("Docker Engine 请求超时 ({} {})", method, path))?
    }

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
        if Path::new("/.dockerenv").exists() {
            return true;
        }
        std::fs::read_to_string("/proc/1/cgroup")
            .map(|c| c.contains("docker") || c.contains("containerd"))
            .unwrap_or(false)
    }

    pub async fn probe_docker_runtime(socket_path: &str) -> Option<DockerRuntimeInfo> {
        if !Path::new(socket_path).exists() {
            return None;
        }
        let (ping_status, _) =
            docker_request(socket_path, "GET", "/_ping", None, Duration::from_secs(3))
                .await
                .ok()?;
        if ping_status != 200 {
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

    pub async fn pull_image(socket_path: &str, image_ref: &str) -> Result<String> {
        let (repo, tag) = crate::updater::split_image_repo_and_tag(image_ref);
        let encoded_repo =
            percent_encoding::utf8_percent_encode(&repo, percent_encoding::NON_ALPHANUMERIC);
        let encoded_tag =
            percent_encoding::utf8_percent_encode(&tag, percent_encoding::NON_ALPHANUMERIC);
        let pull_path = format!(
            "/images/create?fromImage={}&tag={}",
            encoded_repo, encoded_tag
        );
        let (status, body) = docker_request_with_limit(
            socket_path,
            "POST",
            &pull_path,
            None,
            Duration::from_secs(300),
            MAX_DOCKER_PULL_RESPONSE_BYTES,
        )
        .await?;
        if !(200..300).contains(&status) {
            let msg = String::from_utf8_lossy(&body);
            bail!(
                "拉取镜像 {} 失败 (HTTP {}): {}",
                image_ref,
                status,
                msg.trim()
            );
        }
        let body_text = String::from_utf8_lossy(&body);
        for line in body_text.lines() {
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                if let Some(err) = v.get("error").and_then(Value::as_str) {
                    bail!("拉取镜像 {} 失败: {}", image_ref, err);
                }
            }
        }

        let encoded_ref =
            percent_encoding::utf8_percent_encode(image_ref, percent_encoding::NON_ALPHANUMERIC);
        let (img_st, img_body) = docker_request(
            socket_path,
            "GET",
            &format!("/images/{}/json", encoded_ref),
            None,
            Duration::from_secs(15),
        )
        .await?;
        if img_st != 200 {
            bail!("拉取后无法读取镜像 {} 元数据 (HTTP {})", image_ref, img_st);
        }
        let img_json: Value = serde_json::from_slice(&img_body)?;
        Ok(img_json
            .get("Id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string())
    }

    pub async fn trigger_docker_socket_self_update(
        socket_path: &str,
        runtime: &DockerRuntimeInfo,
        target_image: &str,
    ) -> Result<DockerSelfUpdateOutcome> {
        let (outcome, _) =
            trigger_docker_socket_self_update_tracked(socket_path, runtime, target_image).await?;
        Ok(outcome)
    }

    pub(crate) async fn trigger_docker_socket_self_update_tracked(
        socket_path: &str,
        runtime: &DockerRuntimeInfo,
        target_image: &str,
    ) -> Result<(DockerSelfUpdateOutcome, Option<String>)> {
        let pulled_image_id = pull_image(socket_path, target_image).await?;
        if !pulled_image_id.is_empty()
            && pulled_image_id == runtime.current_image_id
            && target_image == runtime.current_image
        {
            return Ok((DockerSelfUpdateOutcome::AlreadyCurrentImage, None));
        }

        if let Ok((list_st, list_body)) = docker_request(
            socket_path,
            "GET",
            "/containers/json?all=1",
            None,
            Duration::from_secs(10),
        )
        .await
        {
            if list_st == 200 {
                if let Ok(Value::Array(items)) = serde_json::from_slice::<Value>(&list_body) {
                    let mut stale_helper_ids = Vec::new();
                    for item in &items {
                        let is_helper =
                            item.get("Names")
                                .and_then(Value::as_array)
                                .is_some_and(|names| {
                                    names.iter().any(|n| {
                                        n.as_str().is_some_and(|s| {
                                            s.trim_start_matches('/')
                                                .starts_with("strmflow-updater-")
                                        })
                                    })
                                });
                        if !is_helper {
                            continue;
                        }
                        let state = item
                            .get("State")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim()
                            .to_ascii_lowercase();
                        if matches!(state.as_str(), "exited" | "dead" | "removing") {
                            if let Some(stale_id) = item
                                .get("Id")
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                stale_helper_ids.push(stale_id.to_string());
                            }
                        } else {
                            bail!("上一次自更新助手仍在收尾健康检查，请等待约 15-30 秒后再触发");
                        }
                    }
                    for stale_id in stale_helper_ids {
                        let encoded_stale_id = percent_encoding::utf8_percent_encode(
                            &stale_id,
                            percent_encoding::NON_ALPHANUMERIC,
                        );
                        let _ = docker_request(
                            socket_path,
                            "DELETE",
                            &format!("/containers/{}?force=true", encoded_stale_id),
                            None,
                            Duration::from_secs(10),
                        )
                        .await;
                    }
                }
            }
        }

        let helper_name = format!("strmflow-updater-{}", uuid::Uuid::new_v4().simple());
        let helper_payload = build_helper_container_payload(runtime, target_image);

        let create_path = format!("/containers/create?name={}", helper_name);
        let (create_st, create_body) = docker_request(
            socket_path,
            "POST",
            &create_path,
            Some(&helper_payload),
            Duration::from_secs(60),
        )
        .await?;
        if !(200..300).contains(&create_st) {
            bail!(
                "创建自更新辅助容器失败 (HTTP {}): {}",
                create_st,
                String::from_utf8_lossy(&create_body).trim()
            );
        }
        let created: Value = serde_json::from_slice(&create_body)?;
        let helper_id = created
            .get("Id")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("Docker 创建辅助容器未返回 Id"))?
            .to_string();

        let start_res = docker_request(
            socket_path,
            "POST",
            &format!("/containers/{}/start", helper_id),
            None,
            Duration::from_secs(30),
        )
        .await;
        match start_res {
            Ok((start_st, _)) if (200..300).contains(&start_st) => {}
            Ok((start_st, start_body)) => {
                let _ = docker_request(
                    socket_path,
                    "DELETE",
                    &format!("/containers/{}?force=true", helper_id),
                    None,
                    Duration::from_secs(10),
                )
                .await;
                bail!(
                    "启动自更新辅助容器失败 (HTTP {}): {}",
                    start_st,
                    String::from_utf8_lossy(&start_body).trim()
                );
            }
            Err(err) => {
                let _ = docker_request(
                    socket_path,
                    "DELETE",
                    &format!("/containers/{}?force=true", helper_id),
                    None,
                    Duration::from_secs(10),
                )
                .await;
                return Err(err).context("启动自更新辅助容器请求失败");
            }
        }

        Ok((
            DockerSelfUpdateOutcome::Started(format!(
                "已拉取镜像 {} 并启动热切换助手，容器即将重启更新（约 10-20 秒后自动恢复）",
                target_image
            )),
            Some(helper_id),
        ))
    }

    /// Inspects a helper container to check whether it has already exited or been auto-removed.
    /// Returns `Some(exit_code)` once the helper is no longer running, or `None` while running
    /// or when the Docker daemon cannot be reached.
    pub(crate) async fn inspect_helper_container_exited(
        socket_path: &str,
        helper_id: &str,
    ) -> Option<Option<i64>> {
        let encoded_id =
            percent_encoding::utf8_percent_encode(helper_id, percent_encoding::NON_ALPHANUMERIC);
        let Ok((status, body)) = docker_request(
            socket_path,
            "GET",
            &format!("/containers/{}/json", encoded_id),
            None,
            Duration::from_secs(5),
        )
        .await
        else {
            return None;
        };
        if status == 404 {
            return Some(None);
        }
        if status != 200 {
            return None;
        }
        let Ok(inspect) = serde_json::from_slice::<Value>(&body) else {
            return None;
        };
        let running = inspect
            .pointer("/State/Running")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if running {
            None
        } else {
            let exit_code = inspect.pointer("/State/ExitCode").and_then(Value::as_i64);
            Some(exit_code)
        }
    }

    #[derive(Debug, Clone, Copy)]
    pub(crate) struct HelperTimings {
        pub pre_stop_delay: Duration,
        pub health_poll_interval: Duration,
        pub health_max_attempts: usize,
        pub no_healthcheck_consecutive_checks: usize,
    }

    impl Default for HelperTimings {
        fn default() -> Self {
            Self {
                pre_stop_delay: Duration::from_millis(1200),
                health_poll_interval: Duration::from_millis(1500),
                health_max_attempts: 40,
                no_healthcheck_consecutive_checks: 3,
            }
        }
    }

    pub async fn run_docker_self_update_helper(
        socket_path: &str,
        container_id: &str,
        new_image: &str,
    ) -> Result<()> {
        run_docker_self_update_helper_with_timings(
            socket_path,
            container_id,
            new_image,
            HelperTimings::default(),
        )
        .await
    }

    pub(crate) async fn run_docker_self_update_helper_with_timings(
        socket_path: &str,
        container_id: &str,
        new_image: &str,
        timings: HelperTimings,
    ) -> Result<()> {
        let encoded_id =
            percent_encoding::utf8_percent_encode(container_id, percent_encoding::NON_ALPHANUMERIC)
                .to_string();
        let (st, body) = docker_request(
            socket_path,
            "GET",
            &format!("/containers/{}/json", encoded_id),
            None,
            Duration::from_secs(15),
        )
        .await?;
        if st != 200 {
            bail!("辅助容器读取目标容器配置失败 (HTTP {})", st);
        }
        let inspect: Value = serde_json::from_slice(&body)?;
        let plan = build_recreate_container_plan(&inspect, new_image)?;

        // Wait briefly so the HTTP response to the Web UI flushes before stopping the old container.
        if !timings.pre_stop_delay.is_zero() {
            tokio::time::sleep(timings.pre_stop_delay).await;
        }

        stop_and_verify_container(socket_path, &encoded_id).await?;

        let rollback_name = format!(
            "{}-rollback-{}",
            plan.container_name,
            uuid::Uuid::new_v4().simple()
        );
        let encoded_rb = percent_encoding::utf8_percent_encode(
            &rollback_name,
            percent_encoding::NON_ALPHANUMERIC,
        );
        let rename_res = docker_request(
            socket_path,
            "POST",
            &format!("/containers/{}/rename?name={}", encoded_id, encoded_rb),
            None,
            Duration::from_secs(15),
        )
        .await;
        let rename_err = match rename_res {
            Ok((ren_st, ren_body)) if !(200..300).contains(&ren_st) => Some(format!(
                "重命名旧容器失败 (HTTP {}): {}",
                ren_st,
                String::from_utf8_lossy(&ren_body).trim()
            )),
            Err(err) => Some(format!("重命名旧容器请求失败: {}", err)),
            Ok(_) => None,
        };
        if let Some(ren_err) = rename_err {
            match restart_stopped_container(socket_path, &encoded_id).await {
                Ok(()) => bail!("{}，已恢复原容器运行", ren_err),
                Err(start_err) => bail!("{}，且恢复原容器运行失败: {}", ren_err, start_err),
            }
        }

        let encoded_orig = percent_encoding::utf8_percent_encode(
            &plan.container_name,
            percent_encoding::NON_ALPHANUMERIC,
        )
        .to_string();
        let mut created_new_id: Option<String> = None;
        let deploy_res = deploy_replacement_container(
            socket_path,
            &encoded_orig,
            &plan,
            timings,
            &mut created_new_id,
        )
        .await;

        if let Err(err) = deploy_res {
            let mut rollback_errors = Vec::new();
            if let Some(new_id) = created_new_id.as_deref() {
                let encoded_new_id = percent_encoding::utf8_percent_encode(
                    new_id,
                    percent_encoding::NON_ALPHANUMERIC,
                )
                .to_string();
                match docker_request(
                    socket_path,
                    "DELETE",
                    &format!("/containers/{}?force=true", encoded_new_id),
                    None,
                    Duration::from_secs(15),
                )
                .await
                {
                    Ok((del_st, del_body)) if !(200..300).contains(&del_st) && del_st != 404 => {
                        rollback_errors.push(format!(
                            "删除失败的新容器 {} 失败 (HTTP {}): {}",
                            new_id,
                            del_st,
                            String::from_utf8_lossy(&del_body).trim()
                        ));
                    }
                    Err(del_err) => {
                        rollback_errors
                            .push(format!("删除失败的新容器 {} 请求失败: {}", new_id, del_err));
                    }
                    Ok(_) => {}
                }
            }
            if let Err(rb_err) =
                rollback_old_container(socket_path, &encoded_id, &encoded_orig).await
            {
                rollback_errors.push(rb_err.to_string());
            }
            if rollback_errors.is_empty() {
                bail!("{}，已自动回滚原容器", err);
            }
            bail!(
                "{}，且自动回滚原容器失败 (old_id={}): {}",
                err,
                container_id,
                rollback_errors.join("; ")
            );
        }

        let _ = docker_request(
            socket_path,
            "DELETE",
            &format!("/containers/{}?force=true", encoded_id),
            None,
            Duration::from_secs(15),
        )
        .await;
        Ok(())
    }

    async fn stop_and_verify_container(socket_path: &str, encoded_id: &str) -> Result<()> {
        let (stop_st, stop_body) = docker_request(
            socket_path,
            "POST",
            &format!("/containers/{}/stop?t=25", encoded_id),
            None,
            Duration::from_secs(40),
        )
        .await
        .context("停止旧容器请求失败")?;
        if !(200..300).contains(&stop_st) && stop_st != 304 {
            bail!(
                "停止旧容器失败 (HTTP {}): {}",
                stop_st,
                String::from_utf8_lossy(&stop_body).trim()
            );
        }

        let (inspect_st, inspect_body) = docker_request(
            socket_path,
            "GET",
            &format!("/containers/{}/json", encoded_id),
            None,
            Duration::from_secs(15),
        )
        .await
        .context("停止后检查旧容器状态失败")?;
        if inspect_st != 200 {
            bail!(
                "停止后检查旧容器状态返回异常 (HTTP {}): {}",
                inspect_st,
                String::from_utf8_lossy(&inspect_body).trim()
            );
        }
        let state_json: Value =
            serde_json::from_slice(&inspect_body).context("解析停止后旧容器状态 JSON 失败")?;
        let running = state_json
            .pointer("/State/Running")
            .and_then(Value::as_bool);
        if running != Some(false) {
            bail!(
                "停止旧容器后 State.Running 仍为 {:?}，已中止更新以避免容器重复运行",
                running
            );
        }
        Ok(())
    }

    async fn deploy_replacement_container(
        socket_path: &str,
        encoded_orig: &str,
        plan: &RecreateContainerPlan,
        timings: HelperTimings,
        created_new_id: &mut Option<String>,
    ) -> Result<()> {
        let (c_st, c_body) = docker_request(
            socket_path,
            "POST",
            &format!("/containers/create?name={}", encoded_orig),
            Some(&plan.create_payload),
            Duration::from_secs(30),
        )
        .await
        .context("创建新容器请求失败")?;
        if !(200..300).contains(&c_st) {
            bail!(
                "创建新容器失败 (HTTP {}): {}",
                c_st,
                String::from_utf8_lossy(&c_body).trim()
            );
        }

        let created: Value =
            serde_json::from_slice(&c_body).context("解析新容器创建响应 JSON 失败")?;
        let new_id = created
            .get("Id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("创建新容器未返回 Id"))?
            .to_string();
        *created_new_id = Some(new_id.clone());

        for attachment in &plan.secondary_networks {
            let encoded_net = percent_encoding::utf8_percent_encode(
                &attachment.network_name,
                percent_encoding::NON_ALPHANUMERIC,
            )
            .to_string();
            let connect_payload = json!({
                "Container": new_id,
                "EndpointConfig": attachment.endpoint_config,
            });
            let (conn_st, conn_body) = docker_request(
                socket_path,
                "POST",
                &format!("/networks/{}/connect", encoded_net),
                Some(&connect_payload),
                Duration::from_secs(15),
            )
            .await
            .with_context(|| format!("挂载附加网络 {} 请求失败", attachment.network_name))?;
            if !(200..300).contains(&conn_st) {
                bail!(
                    "挂载附加网络 {} 失败 (HTTP {}): {}",
                    attachment.network_name,
                    conn_st,
                    String::from_utf8_lossy(&conn_body).trim()
                );
            }
        }

        let encoded_new_id =
            percent_encoding::utf8_percent_encode(&new_id, percent_encoding::NON_ALPHANUMERIC)
                .to_string();
        let (s_st, s_body) = docker_request(
            socket_path,
            "POST",
            &format!("/containers/{}/start", encoded_new_id),
            None,
            Duration::from_secs(30),
        )
        .await
        .context("启动新容器请求失败")?;
        if !(200..300).contains(&s_st) {
            bail!(
                "启动新容器失败 (HTTP {}): {}",
                s_st,
                String::from_utf8_lossy(&s_body).trim()
            );
        }

        // Verify the replacement container stays running and passes healthcheck when configured.
        // Extend polling up to MAX_HEALTH_POLL_BUDGET when Config.Healthcheck.StartPeriod is set
        // and the container remains running in the "starting" state.
        let required_running_checks = timings.no_healthcheck_consecutive_checks.max(1);
        let base_attempts = timings.health_max_attempts;
        let mut start_period_ns = plan
            .create_payload
            .pointer("/Healthcheck/StartPeriod")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let mut max_attempts = base_attempts;
        let mut consecutive_running = 0usize;
        let mut healthy = false;
        let mut attempt = 0usize;
        while attempt < max_attempts {
            attempt += 1;
            if !timings.health_poll_interval.is_zero() {
                tokio::time::sleep(timings.health_poll_interval).await;
            }
            let Ok((i_st, i_body)) = docker_request(
                socket_path,
                "GET",
                &format!("/containers/{}/json", encoded_new_id),
                None,
                Duration::from_secs(10),
            )
            .await
            else {
                consecutive_running = 0;
                if attempt >= base_attempts {
                    break;
                }
                continue;
            };
            if i_st != 200 {
                consecutive_running = 0;
                if attempt >= base_attempts {
                    break;
                }
                continue;
            }
            let Ok(v) = serde_json::from_slice::<Value>(&i_body) else {
                consecutive_running = 0;
                if attempt >= base_attempts {
                    break;
                }
                continue;
            };
            if let Some(sp) = v
                .pointer("/Config/Healthcheck/StartPeriod")
                .and_then(Value::as_u64)
                .filter(|&ns| ns > 0)
            {
                start_period_ns = sp;
            }
            let running = v
                .pointer("/State/Running")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !running {
                break;
            }
            let health_status = v
                .pointer("/State/Health/Status")
                .and_then(Value::as_str)
                .unwrap_or("none");
            if health_status == "healthy" {
                healthy = true;
                break;
            }
            if health_status == "none" {
                consecutive_running += 1;
                if consecutive_running >= required_running_checks {
                    healthy = true;
                    break;
                }
                if attempt >= base_attempts {
                    break;
                }
                continue;
            }
            if health_status == "unhealthy" {
                break;
            }
            if health_status == "starting" && start_period_ns > 0 {
                max_attempts = compute_start_period_attempts(timings, start_period_ns);
            } else if attempt >= base_attempts {
                break;
            }
        }

        if !healthy {
            bail!("新容器未通过启动健康检查");
        }
        Ok(())
    }

    fn compute_start_period_attempts(timings: HelperTimings, start_period_ns: u64) -> usize {
        if start_period_ns == 0 {
            return timings.health_max_attempts;
        }
        let step = if timings.health_poll_interval.is_zero() {
            DEFAULT_HEALTH_POLL_INTERVAL
        } else {
            timings.health_poll_interval
        };
        let base_budget =
            step.saturating_mul(timings.health_max_attempts.min(u32::MAX as usize) as u32);
        let extended_budget = base_budget
            .saturating_add(Duration::from_nanos(start_period_ns))
            .min(MAX_HEALTH_POLL_BUDGET);
        let step_nanos = step.as_nanos().max(1);
        let extended_attempts = extended_budget.as_nanos().div_ceil(step_nanos) as usize;
        extended_attempts.max(timings.health_max_attempts)
    }

    async fn restart_stopped_container(socket_path: &str, encoded_id: &str) -> Result<()> {
        let (st, body) = docker_request(
            socket_path,
            "POST",
            &format!("/containers/{}/start", encoded_id),
            None,
            Duration::from_secs(20),
        )
        .await
        .context("启动原容器请求失败")?;
        if !(200..300).contains(&st) && st != 304 {
            bail!(
                "启动原容器失败 (HTTP {}): {}",
                st,
                String::from_utf8_lossy(&body).trim()
            );
        }
        Ok(())
    }

    async fn rollback_old_container(
        socket_path: &str,
        encoded_old_id: &str,
        encoded_orig: &str,
    ) -> Result<()> {
        let mut errors = Vec::new();
        match docker_request(
            socket_path,
            "POST",
            &format!(
                "/containers/{}/rename?name={}",
                encoded_old_id, encoded_orig
            ),
            None,
            Duration::from_secs(15),
        )
        .await
        {
            Ok((st, body)) if !(200..300).contains(&st) => {
                errors.push(format!(
                    "恢复原容器名称失败 (HTTP {}): {}",
                    st,
                    String::from_utf8_lossy(&body).trim()
                ));
            }
            Err(err) => {
                errors.push(format!("恢复原容器名称请求失败: {}", err));
            }
            Ok(_) => {}
        }

        if let Err(err) = restart_stopped_container(socket_path, encoded_old_id).await {
            errors.push(err.to_string());
        }

        if !errors.is_empty() {
            bail!("{}", errors.join("; "));
        }
        Ok(())
    }
}

#[cfg(not(unix))]
mod unix_impl {
    use super::*;

    pub fn is_running_in_docker() -> bool {
        false
    }

    pub async fn probe_docker_runtime(_socket_path: &str) -> Option<DockerRuntimeInfo> {
        None
    }

    pub async fn trigger_docker_socket_self_update(
        _socket_path: &str,
        _runtime: &DockerRuntimeInfo,
        _target_image: &str,
    ) -> Result<DockerSelfUpdateOutcome> {
        bail!("当前平台不支持 Docker Unix Socket 自更新")
    }

    pub(crate) async fn trigger_docker_socket_self_update_tracked(
        _socket_path: &str,
        _runtime: &DockerRuntimeInfo,
        _target_image: &str,
    ) -> Result<(DockerSelfUpdateOutcome, Option<String>)> {
        bail!("当前平台不支持 Docker Unix Socket 自更新")
    }

    pub(crate) async fn inspect_helper_container_exited(
        _socket_path: &str,
        _helper_id: &str,
    ) -> Option<Option<i64>> {
        None
    }

    pub async fn run_docker_self_update_helper(
        _socket_path: &str,
        _container_id: &str,
        _new_image: &str,
    ) -> Result<()> {
        bail!("当前平台不支持 Docker Unix Socket 自更新")
    }
}

pub use unix_impl::{
    is_running_in_docker, probe_docker_runtime, run_docker_self_update_helper,
    trigger_docker_socket_self_update,
};

pub(crate) use unix_impl::{
    inspect_helper_container_exited, trigger_docker_socket_self_update_tracked,
};

#[cfg(all(unix, test))]
pub(crate) use unix_impl::{
    docker_request, docker_request_with_limit, pull_image,
    run_docker_self_update_helper_with_timings, HelperTimings,
};

#[cfg(test)]
mod http_framing_tests {
    use super::*;

    #[test]
    fn test_http_response_is_complete_without_eof() {
        let partial = b"HTTP/1.1 201 Created\r\nContent-Length: 10\r\n\r\n{\"Id\":\"1";
        assert_eq!(
            http_response_is_complete("POST", partial),
            FramingState::Incomplete
        );

        let complete = b"HTTP/1.1 201 Created\r\nContent-Length: 10\r\n\r\n{\"Id\":\"1\"}";
        assert_eq!(
            http_response_is_complete("POST", complete),
            FramingState::Complete
        );

        let no_content = b"HTTP/1.1 204 No Content\r\n\r\n";
        assert_eq!(
            http_response_is_complete("POST", no_content),
            FramingState::Complete
        );

        let not_modified = b"HTTP/1.1 304 Not Modified\r\n\r\n";
        assert_eq!(
            http_response_is_complete("POST", not_modified),
            FramingState::Complete
        );

        let chunked_partial = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n";
        assert_eq!(
            http_response_is_complete("GET", chunked_partial),
            FramingState::Incomplete
        );

        let chunked_done =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\n\r\n";
        assert_eq!(
            http_response_is_complete("GET", chunked_done),
            FramingState::Complete
        );
    }

    #[test]
    fn test_chunked_overflow_and_malformed_hex_rejected() {
        let huge_hex = b"ffffffffffffffffffffffff\r\nabc\r\n0\r\n\r\n";
        assert_eq!(is_chunked_body_complete(huge_hex), FramingState::Invalid);
        assert!(decode_chunked_body(huge_hex).is_err());

        let usize_max_hex = format!("{:x}\r\nabc\r\n0\r\n\r\n", usize::MAX);
        assert_eq!(
            is_chunked_body_complete(usize_max_hex.as_bytes()),
            FramingState::Invalid
        );
        assert!(decode_chunked_body(usize_max_hex.as_bytes()).is_err());

        let malformed_hex = b"zz\r\nok\r\n0\r\n\r\n";
        assert_eq!(
            is_chunked_body_complete(malformed_hex),
            FramingState::Invalid
        );
        assert!(decode_chunked_body(malformed_hex).is_err());

        let signed_hex = b"+2\r\nok\r\n0\r\n\r\n";
        assert_eq!(is_chunked_body_complete(signed_hex), FramingState::Invalid);
        assert!(decode_chunked_body(signed_hex).is_err());

        let bad_chunk_terminator = b"2\r\nokXX0\r\n\r\n";
        assert_eq!(
            is_chunked_body_complete(bad_chunk_terminator),
            FramingState::Invalid
        );
        assert!(decode_chunked_body(bad_chunk_terminator).is_err());

        let unterminated = b"2\r\nok\r\n";
        assert_eq!(
            is_chunked_body_complete(unterminated),
            FramingState::Incomplete
        );
        assert!(decode_chunked_body(unterminated).is_err());
    }

    #[test]
    fn test_chunked_extensions_and_trailers() {
        let with_ext = b"5;ext=foo;bar=1\r\nhello\r\n6;next\r\n world\r\n0;final=true\r\n\r\n";
        assert_eq!(is_chunked_body_complete(with_ext), FramingState::Complete);
        assert_eq!(decode_chunked_body(with_ext).unwrap(), b"hello world");

        let with_trailers = b"2\r\nok\r\n0\r\nX-Docker-Checksum: sha256:abc\r\nX-Extra: 1\r\n\r\n";
        assert_eq!(
            is_chunked_body_complete(with_trailers),
            FramingState::Complete
        );
        assert_eq!(decode_chunked_body(with_trailers).unwrap(), b"ok");

        let incomplete_trailers = b"2\r\nok\r\n0\r\nX-Docker-Checksum: sha256:abc\r\n";
        assert_eq!(
            is_chunked_body_complete(incomplete_trailers),
            FramingState::Incomplete
        );
        assert!(decode_chunked_body(incomplete_trailers).is_err());

        let invalid_trailers = b"2\r\nok\r\n0\r\nmalformed-trailer-line\r\n\r\n";
        assert_eq!(
            is_chunked_body_complete(invalid_trailers),
            FramingState::Invalid
        );
        assert!(decode_chunked_body(invalid_trailers).is_err());
    }

    #[test]
    fn test_interim_1xx_and_head_and_content_length_bounds() {
        let interim_only = b"HTTP/1.1 100 Continue\r\n\r\n";
        assert_eq!(
            http_response_is_complete("POST", interim_only),
            FramingState::Incomplete
        );
        assert!(parse_http_response("POST", interim_only).is_err());

        let interim_then_ok =
            b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 102 Processing\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\ndone";
        assert_eq!(
            http_response_is_complete("POST", interim_then_ok),
            FramingState::Complete
        );
        let (status, body) = parse_http_response("POST", interim_then_ok).unwrap();
        assert_eq!(status, 200);
        assert_eq!(body, b"done");

        let head_resp = b"HTTP/1.1 200 OK\r\nContent-Length: 1024\r\n\r\n";
        assert_eq!(
            http_response_is_complete("HEAD", head_resp),
            FramingState::Complete
        );
        let (head_status, head_body) = parse_http_response("HEAD", head_resp).unwrap();
        assert_eq!(head_status, 200);
        assert!(head_body.is_empty());

        let trailing_bytes = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhelloEXTRA_GARBAGE";
        assert_eq!(
            http_response_is_complete("GET", trailing_bytes),
            FramingState::Complete
        );
        let (st, truncated_body) = parse_http_response("GET", trailing_bytes).unwrap();
        assert_eq!(st, 200);
        assert_eq!(truncated_body, b"hello");

        let short_body = b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort";
        assert_eq!(
            http_response_is_complete("GET", short_body),
            FramingState::Incomplete
        );
        assert!(parse_http_response("GET", short_body).is_err());

        let conflicting_cl =
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 4\r\n\r\nabcd";
        assert_eq!(
            http_response_is_complete("GET", conflicting_cl),
            FramingState::Invalid
        );
        assert!(parse_http_response("GET", conflicting_cl).is_err());
    }
}
