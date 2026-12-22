#[cfg(any(unix, test))]
use anyhow::Context;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
#[cfg(any(unix, test))]
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt};

pub const DEFAULT_DOCKER_SOCKET_PATH: &str = "/var/run/docker.sock";
pub const HELPER_ROLE_LABEL_KEY: &str = "io.strmflow.role";
pub const HELPER_ROLE_LABEL_VALUE: &str = "docker-self-update-helper";
pub const HELPER_TARGET_CONTAINER_LABEL_KEY: &str = "io.strmflow.target-container-id";
pub const HELPER_RESTART_MAX_RETRIES: u64 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DockerSelfUpdateOutcome {
    AlreadyCurrentImage,
    Started(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperOutcome {
    Completed,
    RecoveredRollback(String),
    Aborted(String),
}

impl HelperOutcome {
    pub fn process_exit_code(result: &Result<Self>) -> i32 {
        match result {
            Ok(_) => 0,
            Err(_) => 1,
        }
    }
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
pub(crate) const MAX_HTTP_HEADER_BYTES: usize = 64 * 1024;
#[cfg(any(unix, test))]
const MAX_CHUNK_LINE_BYTES: usize = 8 * 1024;

#[cfg(unix)]
pub(crate) const MAX_PULL_ERROR_BODY_BYTES: usize = 64 * 1024;
#[cfg(unix)]
const MAX_PULL_NDJSON_LINE_BYTES: usize = 256 * 1024;
#[cfg(unix)]
pub(crate) const MAX_DOCKER_CONTROL_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

#[cfg(any(unix, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ParsedResponseHead {
    status: u16,
    content_length: Option<usize>,
    is_chunked: bool,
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
async fn read_crlf_line_bounded<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max_bytes: usize,
    out: &mut Vec<u8>,
    limit_label: &str,
) -> Result<Option<usize>> {
    out.clear();
    let mut consumed_total = 0usize;
    loop {
        let avail = reader.fill_buf().await?;
        if avail.is_empty() {
            if out.is_empty() {
                return Ok(None);
            }
            bail!("premature EOF while reading {}", limit_label);
        }

        let newline_pos = avail.iter().position(|&b| b == b'\n');
        let take = match newline_pos {
            Some(idx) => idx + 1,
            None => avail.len(),
        };
        let next_total = consumed_total
            .checked_add(take)
            .ok_or_else(|| anyhow!("{} size overflow", limit_label))?;
        if next_total > max_bytes {
            bail!(
                "{} exceeds maximum size limit of {} bytes",
                limit_label,
                max_bytes
            );
        }

        out.extend_from_slice(&avail[..take]);
        reader.consume(take);
        consumed_total = next_total;

        if newline_pos.is_some() {
            if !out.ends_with(b"\r\n") {
                bail!("malformed line ending in {}", limit_label);
            }
            out.truncate(out.len() - 2);
            return Ok(Some(consumed_total));
        }
    }
}

#[cfg(any(unix, test))]
fn parse_status_line(raw_line: &[u8]) -> Result<u16> {
    let status_line =
        std::str::from_utf8(raw_line).context("invalid UTF-8 in Docker HTTP response")?;
    let mut status_parts = status_line.split_whitespace();
    let version = status_parts.next().unwrap_or("");
    let Some(status_str) = status_parts.next() else {
        bail!("missing HTTP status code in '{}'", status_line);
    };
    if !version.starts_with("HTTP/") {
        bail!("invalid HTTP version in status line '{}'", status_line);
    }
    status_str
        .parse::<u16>()
        .with_context(|| format!("invalid HTTP status code in '{}'", status_line))
}

#[cfg(any(unix, test))]
fn parse_header_line(
    raw_line: &[u8],
    content_length: &mut Option<usize>,
    is_chunked: &mut bool,
) -> Result<()> {
    let line = std::str::from_utf8(raw_line).context("invalid UTF-8 in Docker HTTP response")?;
    let Some((k, v)) = line.split_once(':') else {
        bail!("malformed HTTP header line '{}'", line);
    };
    let name = k.trim();
    if name.is_empty() {
        bail!("empty HTTP header name in '{}'", line);
    }
    let val = v.trim();
    if name.eq_ignore_ascii_case("content-length") {
        if val.is_empty() || !val.bytes().all(|b| b.is_ascii_digit()) {
            bail!("invalid Content-Length header '{}'", val);
        }
        let parsed = val
            .parse::<usize>()
            .with_context(|| format!("invalid Content-Length header '{}'", val))?;
        if let Some(prev) = *content_length {
            if prev != parsed {
                bail!(
                    "conflicting Content-Length headers ({} vs {})",
                    prev,
                    parsed
                );
            }
        }
        *content_length = Some(parsed);
    } else if name.eq_ignore_ascii_case("transfer-encoding")
        && val
            .split(',')
            .any(|token| token.trim().eq_ignore_ascii_case("chunked"))
    {
        *is_chunked = true;
    }
    Ok(())
}

#[cfg(any(unix, test))]
async fn read_http_response_head<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max_header_bytes: usize,
) -> Result<ParsedResponseHead> {
    let mut total_header_bytes = 0usize;
    let mut line_buf = Vec::new();

    loop {
        let remaining_budget = max_header_bytes.saturating_sub(total_header_bytes);
        if remaining_budget == 0 {
            bail!(
                "HTTP response headers exceed maximum size limit of {} bytes",
                max_header_bytes
            );
        }
        let Some(status_bytes) =
            read_crlf_line_bounded(reader, remaining_budget, &mut line_buf, "HTTP status line")
                .await?
        else {
            if total_header_bytes == 0 {
                bail!("Docker Engine 提前关闭连接，未返回 HTTP 响应");
            }
            bail!("malformed or incomplete HTTP response from Docker Engine");
        };
        total_header_bytes += status_bytes;

        let status = parse_status_line(&line_buf)?;
        let is_interim = (100..200).contains(&status);
        let mut content_length: Option<usize> = None;
        let mut is_chunked = false;

        loop {
            let remaining = max_header_bytes.saturating_sub(total_header_bytes);
            if remaining == 0 {
                bail!(
                    "HTTP response headers exceed maximum size limit of {} bytes",
                    max_header_bytes
                );
            }
            let Some(line_bytes) =
                read_crlf_line_bounded(reader, remaining, &mut line_buf, "HTTP response headers")
                    .await?
            else {
                bail!("malformed or incomplete HTTP response from Docker Engine");
            };
            total_header_bytes += line_bytes;

            if line_buf.is_empty() {
                break;
            }
            if is_interim {
                let _ = std::str::from_utf8(&line_buf)
                    .context("invalid UTF-8 in Docker HTTP response")?;
            } else {
                parse_header_line(&line_buf, &mut content_length, &mut is_chunked)?;
            }
        }

        // Skip leading 1xx interim header blocks (e.g. 100 Continue) before reading the final response.
        if is_interim {
            continue;
        }

        return Ok(ParsedResponseHead {
            status,
            content_length,
            is_chunked,
        });
    }
}

#[cfg(any(unix, test))]
async fn read_chunked_trailers<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max_trailer_bytes: usize,
) -> Result<()> {
    let mut total_bytes = 0usize;
    let mut line_buf = Vec::new();
    loop {
        let remaining = max_trailer_bytes.saturating_sub(total_bytes);
        if remaining == 0 {
            bail!(
                "HTTP chunked trailers exceed maximum size limit of {} bytes",
                max_trailer_bytes
            );
        }
        let Some(consumed) =
            read_crlf_line_bounded(reader, remaining, &mut line_buf, "HTTP chunked trailer")
                .await?
        else {
            bail!("unterminated HTTP chunked trailer");
        };
        total_bytes += consumed;
        if line_buf.is_empty() {
            return Ok(());
        }
        let Ok(line_str) = std::str::from_utf8(&line_buf) else {
            bail!("malformed HTTP chunked trailer");
        };
        let Some((name, _)) = line_str.split_once(':') else {
            bail!("malformed HTTP chunked trailer");
        };
        if name.trim().is_empty() {
            bail!("malformed HTTP chunked trailer");
        }
    }
}

#[cfg(any(unix, test))]
async fn read_chunked_body_streaming<R, F>(
    reader: &mut R,
    status: u16,
    on_chunk: &mut F,
) -> Result<()>
where
    R: AsyncBufRead + Unpin,
    F: FnMut(u16, &[u8]) -> Result<()>,
{
    let mut line_buf = Vec::new();
    loop {
        let Some(_) = read_crlf_line_bounded(
            reader,
            MAX_CHUNK_LINE_BYTES,
            &mut line_buf,
            "HTTP chunk size line",
        )
        .await?
        else {
            bail!("unterminated HTTP chunked body");
        };
        let chunk_len = parse_chunk_size(&line_buf)?;
        if chunk_len == 0 {
            return read_chunked_trailers(reader, MAX_HTTP_HEADER_BYTES).await;
        }

        let mut remaining = chunk_len;
        while remaining > 0 {
            let avail = reader.fill_buf().await?;
            if avail.is_empty() {
                bail!("truncated HTTP chunked body");
            }
            let take = avail.len().min(remaining);
            on_chunk(status, &avail[..take])?;
            reader.consume(take);
            remaining -= take;
        }

        let mut crlf = [0u8; 2];
        match reader.read_exact(&mut crlf).await {
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => {
                bail!("truncated HTTP chunked body");
            }
            Err(err) => return Err(err.into()),
        }
        if &crlf != b"\r\n" {
            bail!("malformed HTTP chunk terminator");
        }
    }
}

/// Parses an HTTP/1.1 response in a single pass and streams decoded body bytes to `on_chunk`,
/// supporting leading `1xx` interim blocks, `HEAD`/`204`/`304`, `Transfer-Encoding: chunked`,
/// `Content-Length`, and EOF-terminated bodies.
#[cfg(any(unix, test))]
pub(crate) async fn read_http_response_streaming<R, F>(
    reader: &mut R,
    method: &str,
    mut on_chunk: F,
) -> Result<u16>
where
    R: AsyncBufRead + Unpin,
    F: FnMut(u16, &[u8]) -> Result<()>,
{
    let head = read_http_response_head(reader, MAX_HTTP_HEADER_BYTES).await?;
    if method.eq_ignore_ascii_case("HEAD") || head.status == 204 || head.status == 304 {
        return Ok(head.status);
    }

    if head.is_chunked {
        read_chunked_body_streaming(reader, head.status, &mut on_chunk).await?;
        return Ok(head.status);
    }

    if let Some(expected) = head.content_length {
        let mut remaining = expected;
        let mut received = 0usize;
        while remaining > 0 {
            let avail = reader.fill_buf().await?;
            if avail.is_empty() {
                bail!(
                    "truncated HTTP response body from Docker Engine: expected {} bytes, got {}",
                    expected,
                    received
                );
            }
            let take = avail.len().min(remaining);
            on_chunk(head.status, &avail[..take])?;
            reader.consume(take);
            remaining -= take;
            received += take;
        }
        return Ok(head.status);
    }

    loop {
        let avail = reader.fill_buf().await?;
        if avail.is_empty() {
            break;
        }
        let len = avail.len();
        on_chunk(head.status, avail)?;
        reader.consume(len);
    }
    Ok(head.status)
}

#[cfg(any(unix, test))]
struct PullNdjsonScanner {
    line_buf: Vec<u8>,
    max_line_bytes: usize,
}

#[cfg(any(unix, test))]
impl PullNdjsonScanner {
    fn new(max_line_bytes: usize) -> Self {
        Self {
            line_buf: Vec::new(),
            max_line_bytes,
        }
    }

    fn check_line(raw_line: &[u8], image_ref: &str) -> Result<()> {
        let trimmed = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
        if trimmed.is_empty() {
            return Ok(());
        }
        if let Ok(v) = serde_json::from_slice::<Value>(trimmed) {
            if let Some(err) = v.get("error").and_then(Value::as_str) {
                bail!("拉取镜像 {} 失败: {}", image_ref, err);
            }
        }
        Ok(())
    }

    fn push(&mut self, chunk: &[u8], image_ref: &str) -> Result<()> {
        let mut rest = chunk;
        while let Some(nl) = rest.iter().position(|&b| b == b'\n') {
            let part = &rest[..nl];
            if self.line_buf.is_empty() {
                if part.len() > self.max_line_bytes {
                    bail!(
                        "拉取镜像 {} 失败: Docker Engine 返回的单行进度超过 {} 字节限制",
                        image_ref,
                        self.max_line_bytes
                    );
                }
                Self::check_line(part, image_ref)?;
            } else {
                let next_len = self
                    .line_buf
                    .len()
                    .checked_add(part.len())
                    .ok_or_else(|| anyhow!("拉取镜像 {} 失败: 响应行长度溢出", image_ref))?;
                if next_len > self.max_line_bytes {
                    bail!(
                        "拉取镜像 {} 失败: Docker Engine 返回的单行进度超过 {} 字节限制",
                        image_ref,
                        self.max_line_bytes
                    );
                }
                self.line_buf.extend_from_slice(part);
                Self::check_line(&self.line_buf, image_ref)?;
                self.line_buf.clear();
            }
            rest = &rest[nl + 1..];
        }

        if !rest.is_empty() {
            let next_len = self
                .line_buf
                .len()
                .checked_add(rest.len())
                .ok_or_else(|| anyhow!("拉取镜像 {} 失败: 响应行长度溢出", image_ref))?;
            if next_len > self.max_line_bytes {
                bail!(
                    "拉取镜像 {} 失败: Docker Engine 返回的单行进度超过 {} 字节限制",
                    image_ref,
                    self.max_line_bytes
                );
            }
            self.line_buf.extend_from_slice(rest);
        }
        Ok(())
    }

    fn finish(&mut self, image_ref: &str) -> Result<()> {
        if !self.line_buf.is_empty() {
            Self::check_line(&self.line_buf, image_ref)?;
            self.line_buf.clear();
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn parse_http_response(method: &str, raw: &[u8]) -> Result<(u16, Vec<u8>)> {
    let mut cursor = std::io::Cursor::new(raw);
    let mut body = Vec::new();
    let status = futures::executor::block_on(read_http_response_streaming(
        &mut cursor,
        method,
        |_status, chunk| {
            body.extend_from_slice(chunk);
            Ok(())
        },
    ))?;
    Ok((status, body))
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
    let log_format = std::env::var("STRMFLOW_LOG_FORMAT").ok();
    let log_level = std::env::var("STRMFLOW_LOG_LEVEL").ok();
    build_helper_container_payload_with_env(
        runtime,
        target_image,
        log_format.as_deref(),
        log_level.as_deref(),
    )
}

pub(crate) fn build_helper_container_payload_with_env(
    runtime: &DockerRuntimeInfo,
    target_image: &str,
    log_format: Option<&str>,
    log_level: Option<&str>,
) -> Value {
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
    let effective_log_format = log_format
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("text");
    let effective_log_level = log_level
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("info");
    json!({
        "Image": helper_image,
        "User": "0:0",
        "Labels": {
            HELPER_ROLE_LABEL_KEY: HELPER_ROLE_LABEL_VALUE,
            HELPER_TARGET_CONTAINER_LABEL_KEY: runtime.container_id,
        },
        "Env": [
            format!("STRMFLOW_LOG_FORMAT={}", effective_log_format),
            format!("STRMFLOW_LOG_LEVEL={}", effective_log_level)
        ],
        "Entrypoint": ["/usr/local/bin/strmflow"],
        "Cmd": [
            "--docker-self-update",
            "--container-id",
            runtime.container_id,
            "--image",
            target_image
        ],
        "HostConfig": {
            "AutoRemove": false,
            "RestartPolicy": {
                "Name": "on-failure",
                "MaximumRetryCount": HELPER_RESTART_MAX_RETRIES
            },
            "Binds": [format!("{}:{}", host_sock, DEFAULT_DOCKER_SOCKET_PATH)]
        }
    })
}

/// Extracts the original container name when a container has been renamed with the
/// `-rollback-<32-hex-uuid>` convention during a self-update cutover.
#[cfg(any(unix, test))]
pub(crate) fn derive_original_name_from_rollback(container_name: &str) -> Option<&str> {
    let trimmed = container_name.trim().trim_start_matches('/');
    let (orig, suffix) = trimmed.rsplit_once("-rollback-")?;
    if orig.is_empty() || suffix.len() != 32 || !suffix.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(orig)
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

#[cfg(any(unix, test))]
fn cgroup_indicates_container(cgroup: &str) -> bool {
    const MARKERS: &[&str] = &[
        "docker",
        "containerd",
        "kubepods",
        "libpod",
        "podman",
        "crio",
    ];
    cgroup
        .lines()
        .any(|line| MARKERS.iter().any(|marker| line.contains(marker)))
}

#[cfg(any(unix, test))]
fn mountinfo_indicates_container(mountinfo: &str) -> bool {
    const ROOT_STORAGE_MARKERS: &[&str] = &[
        "/docker/",
        "/overlay2/",
        "/containers/storage/",
        "/containerd/",
        "/crio/",
        "/libpod/",
        "/podman/",
    ];
    const CONTAINER_MOUNT_MARKERS: &[&str] = &[
        "/docker/containers/",
        "/containers/storage/",
        "/overlay-containers/",
        "/containerd/",
        "/crio/",
        "/libpod/",
        "/sandboxes/",
        "/kubepods/",
        "/pods/",
    ];

    for line in mountinfo.lines() {
        let Some((prefix, suffix)) = line.split_once(" - ") else {
            continue;
        };
        let mut fields = prefix.split_whitespace();
        let (_id, _parent, _dev, Some(root), Some(mount_point)) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            continue;
        };

        if matches!(mount_point, "/.dockerenv" | "/run/.containerenv") {
            return true;
        }
        if matches!(
            mount_point,
            "/etc/hosts" | "/etc/hostname" | "/etc/resolv.conf" | "/dev/shm"
        ) && CONTAINER_MOUNT_MARKERS
            .iter()
            .any(|marker| root.contains(marker))
        {
            return true;
        }
        if mount_point == "/"
            && ROOT_STORAGE_MARKERS
                .iter()
                .any(|marker| root.contains(marker) || suffix.contains(marker))
        {
            return true;
        }
    }
    false
}

#[cfg(any(unix, test))]
pub(crate) fn is_container_environment_from_signals(
    dockerenv_exists: bool,
    containerenv_exists: bool,
    cgroup_content: Option<&str>,
    mountinfo_content: Option<&str>,
    docker_socket_env: Option<&str>,
) -> bool {
    if docker_socket_env.is_some_and(|v| !v.trim().is_empty()) {
        return true;
    }
    if dockerenv_exists || containerenv_exists {
        return true;
    }
    if cgroup_content.is_some_and(cgroup_indicates_container) {
        return true;
    }
    mountinfo_content.is_some_and(mountinfo_indicates_container)
}

#[cfg(unix)]
mod unix_impl {
    use super::*;
    use std::path::Path;
    use std::time::Duration;
    use tokio::io::{AsyncWriteExt, BufReader};
    use tokio::net::UnixStream;

    const MAX_HEALTH_POLL_BUDGET: Duration = Duration::from_secs(180);
    const DEFAULT_HEALTH_POLL_INTERVAL: Duration = Duration::from_millis(1500);
    const MAX_RETAINED_EXITED_HELPERS: usize = 3;

    #[derive(Debug, Default)]
    struct RollbackOutcome {
        rename_error: Option<String>,
        start_error: Option<String>,
    }

    impl RollbackOutcome {
        fn is_ok(&self) -> bool {
            self.rename_error.is_none() && self.start_error.is_none()
        }

        fn push_errors_into(&self, out: &mut Vec<String>) {
            if let Some(err) = &self.rename_error {
                out.push(err.clone());
            }
            if let Some(err) = &self.start_error {
                out.push(err.clone());
            }
        }
    }

    async fn send_docker_http_request(
        socket_path: &str,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<BufReader<UnixStream>> {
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
        Ok(BufReader::new(stream))
    }

    async fn docker_request_stream<F>(
        socket_path: &str,
        method: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
        on_chunk: F,
    ) -> Result<u16>
    where
        F: FnMut(u16, &[u8]) -> Result<()>,
    {
        tokio::time::timeout(timeout, async {
            let mut reader = send_docker_http_request(socket_path, method, path, body).await?;
            read_http_response_streaming(&mut reader, method, on_chunk).await
        })
        .await
        .map_err(|_| anyhow!("Docker Engine 请求超时 ({} {})", method, path))?
    }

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
        let mut resp_body = Vec::new();
        let status = docker_request_stream(
            socket_path,
            method,
            path,
            body,
            timeout,
            |_status, chunk| {
                let next_len = resp_body
                    .len()
                    .checked_add(chunk.len())
                    .ok_or_else(|| anyhow!("Docker Engine 响应大小溢出 ({} {})", method, path))?;
                if next_len > max_response_bytes {
                    bail!(
                        "Docker Engine 响应超过最大缓冲限制 {} 字节 ({} {})",
                        max_response_bytes,
                        method,
                        path
                    );
                }
                resp_body.extend_from_slice(chunk);
                Ok(())
            },
        )
        .await?;
        Ok((status, resp_body))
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

        let mut scanner = PullNdjsonScanner::new(MAX_PULL_NDJSON_LINE_BYTES);
        let mut error_body = Vec::new();
        let status = docker_request_stream(
            socket_path,
            "POST",
            &pull_path,
            None,
            Duration::from_secs(300),
            |status, chunk| {
                if (200..300).contains(&status) {
                    scanner.push(chunk, image_ref)
                } else {
                    let remaining = MAX_PULL_ERROR_BODY_BYTES.saturating_sub(error_body.len());
                    if remaining > 0 {
                        let take = chunk.len().min(remaining);
                        error_body.extend_from_slice(&chunk[..take]);
                    }
                    Ok(())
                }
            },
        )
        .await?;
        if !(200..300).contains(&status) {
            let msg = String::from_utf8_lossy(&error_body);
            bail!(
                "拉取镜像 {} 失败 (HTTP {}): {}",
                image_ref,
                status,
                msg.trim()
            );
        }
        scanner.finish(image_ref)?;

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

    const STALE_CREATED_HELPER_GRACE_SECS: i64 = 30;

    async fn wait_shutdown_signal(shutdown_rx: &mut Option<tokio::sync::watch::Receiver<bool>>) {
        match shutdown_rx.as_mut() {
            Some(rx) => {
                if *rx.borrow() {
                    return;
                }
                loop {
                    if rx.changed().await.is_err() {
                        std::future::pending::<()>().await;
                    }
                    if *rx.borrow() {
                        return;
                    }
                }
            }
            None => std::future::pending::<()>().await,
        }
    }

    struct UnstartedHelperGuard {
        socket_path: String,
        helper_id: String,
        armed: bool,
    }

    impl UnstartedHelperGuard {
        fn new(socket_path: &str, helper_id: String) -> Self {
            Self {
                socket_path: socket_path.to_string(),
                helper_id,
                armed: true,
            }
        }

        fn disarm(&mut self) {
            self.armed = false;
        }
    }

    impl Drop for UnstartedHelperGuard {
        fn drop(&mut self) {
            if !self.armed {
                return;
            }
            let socket_path = std::mem::take(&mut self.socket_path);
            let helper_id = std::mem::take(&mut self.helper_id);
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    let encoded = percent_encoding::utf8_percent_encode(
                        &helper_id,
                        percent_encoding::NON_ALPHANUMERIC,
                    );
                    let _ = docker_request(
                        &socket_path,
                        "DELETE",
                        &format!("/containers/{}?force=true", encoded),
                        None,
                        Duration::from_secs(10),
                    )
                    .await;
                });
            }
        }
    }

    pub async fn trigger_docker_socket_self_update(
        socket_path: &str,
        runtime: &DockerRuntimeInfo,
        target_image: &str,
    ) -> Result<DockerSelfUpdateOutcome> {
        let (outcome, _) = trigger_docker_socket_self_update_tracked_with_cancel(
            socket_path,
            runtime,
            target_image,
            None,
        )
        .await?;
        Ok(outcome)
    }

    async fn guard_and_prune_helper_containers(socket_path: &str) -> Result<()> {
        let (list_st, list_body) = match docker_request(
            socket_path,
            "GET",
            "/containers/json?all=1",
            None,
            Duration::from_secs(10),
        )
        .await
        {
            Ok(resp) => resp,
            Err(err) => {
                tracing::warn!(
                    component = "docker_updater",
                    stage = "list_helpers",
                    error = %err,
                    "Failed to list existing updater helper containers; continuing self-update"
                );
                return Ok(());
            }
        };
        if list_st != 200 {
            tracing::warn!(
                component = "docker_updater",
                stage = "list_helpers",
                status = list_st,
                body = %String::from_utf8_lossy(&list_body).trim(),
                "Docker returned non-200 while listing updater helper containers; continuing self-update"
            );
            return Ok(());
        }
        let Ok(Value::Array(items)) = serde_json::from_slice::<Value>(&list_body) else {
            tracing::warn!(
                component = "docker_updater",
                stage = "list_helpers",
                "Failed to parse updater helper container list JSON; continuing self-update"
            );
            return Ok(());
        };

        let now_secs = chrono::Utc::now().timestamp();
        let mut exited_helpers: Vec<(i64, String)> = Vec::new();
        let mut stale_created_helpers: Vec<String> = Vec::new();
        for item in &items {
            let is_helper = item
                .get("Names")
                .and_then(Value::as_array)
                .is_some_and(|names| {
                    names.iter().any(|n| {
                        n.as_str().is_some_and(|s| {
                            s.trim_start_matches('/').starts_with("strmflow-updater-")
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
            let helper_id = item
                .get("Id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let created = item.get("Created").and_then(Value::as_i64).unwrap_or(0);
            if matches!(state.as_str(), "exited" | "dead") {
                if let Some(stale_id) = helper_id {
                    exited_helpers.push((created, stale_id.to_string()));
                }
            } else if state == "created" {
                let is_fresh = created > 0
                    && now_secs.saturating_sub(created) < STALE_CREATED_HELPER_GRACE_SECS;
                if is_fresh {
                    bail!("上一次自更新助手仍在收尾健康检查，请等待约 15-30 秒后再触发");
                }
                if let Some(stale_id) = helper_id {
                    stale_created_helpers.push(stale_id.to_string());
                }
            } else if state != "removing" {
                bail!("上一次自更新助手仍在收尾健康检查，请等待约 15-30 秒后再触发");
            }
        }

        // Retain the newest exited helper containers for post-mortem `docker logs` inspection.
        exited_helpers.sort_by_key(|a| std::cmp::Reverse(a.0));
        let to_prune = stale_created_helpers.into_iter().chain(
            exited_helpers
                .into_iter()
                .skip(MAX_RETAINED_EXITED_HELPERS)
                .map(|(_, stale_id)| stale_id),
        );
        for stale_id in to_prune {
            let encoded_stale_id = percent_encoding::utf8_percent_encode(
                &stale_id,
                percent_encoding::NON_ALPHANUMERIC,
            );
            match docker_request(
                socket_path,
                "DELETE",
                &format!("/containers/{}?force=true", encoded_stale_id),
                None,
                Duration::from_secs(10),
            )
            .await
            {
                Ok((del_st, _)) if (200..300).contains(&del_st) || del_st == 404 => {
                    tracing::info!(
                        component = "docker_updater",
                        stage = "prune_exited_helpers",
                        helper_id = %stale_id,
                        status = del_st,
                        "Pruned stale updater helper container"
                    );
                }
                Ok((del_st, del_body)) => {
                    tracing::warn!(
                        component = "docker_updater",
                        stage = "prune_exited_helpers",
                        helper_id = %stale_id,
                        status = del_st,
                        body = %String::from_utf8_lossy(&del_body).trim(),
                        "Failed to prune stale updater helper container; continuing self-update"
                    );
                }
                Err(err) => {
                    tracing::warn!(
                        component = "docker_updater",
                        stage = "prune_exited_helpers",
                        helper_id = %stale_id,
                        error = %err,
                        "Failed to request pruning of stale updater helper container; continuing self-update"
                    );
                }
            }
        }
        Ok(())
    }

    pub(crate) async fn trigger_docker_socket_self_update_tracked_with_cancel(
        socket_path: &str,
        runtime: &DockerRuntimeInfo,
        target_image: &str,
        mut shutdown_rx: Option<tokio::sync::watch::Receiver<bool>>,
    ) -> Result<(DockerSelfUpdateOutcome, Option<String>)> {
        if shutdown_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
            bail!("服务正在关闭，已取消 Docker 自更新");
        }
        let started = std::time::Instant::now();
        let pulled_image_id = tokio::select! {
            biased;
            _ = wait_shutdown_signal(&mut shutdown_rx) => {
                bail!("服务正在关闭，已取消 Docker 自更新");
            }
            res = pull_image(socket_path, target_image) => res?,
        };
        if !pulled_image_id.is_empty()
            && pulled_image_id == runtime.current_image_id
            && target_image == runtime.current_image
        {
            tracing::info!(
                component = "docker_updater",
                stage = "pull_image",
                target_image = %target_image,
                duration_ms = started.elapsed().as_millis() as u64,
                "Pulled Docker image matches running container image; skipping helper launch"
            );
            return Ok((DockerSelfUpdateOutcome::AlreadyCurrentImage, None));
        }

        tokio::select! {
            biased;
            _ = wait_shutdown_signal(&mut shutdown_rx) => {
                bail!("服务正在关闭，已取消 Docker 自更新");
            }
            res = guard_and_prune_helper_containers(socket_path) => res?,
        }

        let helper_name = format!("strmflow-updater-{}", uuid::Uuid::new_v4().simple());
        let helper_payload = build_helper_container_payload(runtime, target_image);

        let create_path = format!("/containers/create?name={}", helper_name);
        let (create_st, create_body) = tokio::select! {
            biased;
            _ = wait_shutdown_signal(&mut shutdown_rx) => {
                bail!("服务正在关闭，已取消 Docker 自更新");
            }
            res = docker_request(
                socket_path,
                "POST",
                &create_path,
                Some(&helper_payload),
                Duration::from_secs(60),
            ) => res?,
        };
        if !(200..300).contains(&create_st) {
            tracing::warn!(
                component = "docker_updater",
                stage = "create_helper",
                target_image = %target_image,
                status = create_st,
                duration_ms = started.elapsed().as_millis() as u64,
                "Failed to create Docker self-update helper container"
            );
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
        let mut helper_guard = UnstartedHelperGuard::new(socket_path, helper_id.clone());

        let start_path = format!("/containers/{}/start", helper_id);
        let start_res = tokio::select! {
            biased;
            _ = wait_shutdown_signal(&mut shutdown_rx) => {
                let _ = docker_request(
                    socket_path,
                    "DELETE",
                    &format!("/containers/{}?force=true", helper_id),
                    None,
                    Duration::from_secs(10),
                )
                .await;
                helper_guard.disarm();
                bail!("服务正在关闭，已取消 Docker 自更新");
            }
            res = docker_request(
                socket_path,
                "POST",
                &start_path,
                None,
                Duration::from_secs(30),
            ) => res,
        };
        match start_res {
            Ok((start_st, _)) if (200..300).contains(&start_st) => {
                helper_guard.disarm();
            }
            Ok((start_st, start_body)) => {
                tracing::warn!(
                    component = "docker_updater",
                    stage = "start_helper",
                    target_image = %target_image,
                    helper_id = %helper_id,
                    status = start_st,
                    duration_ms = started.elapsed().as_millis() as u64,
                    "Failed to start Docker self-update helper container; cleaning up"
                );
                let _ = docker_request(
                    socket_path,
                    "DELETE",
                    &format!("/containers/{}?force=true", helper_id),
                    None,
                    Duration::from_secs(10),
                )
                .await;
                helper_guard.disarm();
                bail!(
                    "启动自更新辅助容器失败 (HTTP {}): {}",
                    start_st,
                    String::from_utf8_lossy(&start_body).trim()
                );
            }
            Err(err) => {
                tracing::warn!(
                    component = "docker_updater",
                    stage = "start_helper",
                    target_image = %target_image,
                    helper_id = %helper_id,
                    duration_ms = started.elapsed().as_millis() as u64,
                    error = %err,
                    "Transport error while starting Docker self-update helper container; cleaning up"
                );
                let _ = docker_request(
                    socket_path,
                    "DELETE",
                    &format!("/containers/{}?force=true", helper_id),
                    None,
                    Duration::from_secs(10),
                )
                .await;
                helper_guard.disarm();
                return Err(err).context("启动自更新辅助容器请求失败");
            }
        }

        tracing::info!(
            component = "docker_updater",
            stage = "start_helper",
            target_image = %target_image,
            helper_id = %helper_id,
            duration_ms = started.elapsed().as_millis() as u64,
            "Started Docker self-update helper container"
        );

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
        let restarting = inspect
            .pointer("/State/Restarting")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if running || restarting {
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
        pub stop_inspect_timeout: Duration,
        pub create_timeout: Duration,
    }

    impl Default for HelperTimings {
        fn default() -> Self {
            Self {
                pre_stop_delay: Duration::from_millis(1200),
                health_poll_interval: Duration::from_millis(1500),
                health_max_attempts: 40,
                no_healthcheck_consecutive_checks: 3,
                stop_inspect_timeout: Duration::from_secs(15),
                create_timeout: Duration::from_secs(30),
            }
        }
    }

    pub async fn run_docker_self_update_helper(
        socket_path: &str,
        container_id: &str,
        new_image: &str,
    ) -> Result<HelperOutcome> {
        run_docker_self_update_helper_with_timings(
            socket_path,
            container_id,
            new_image,
            HelperTimings::default(),
        )
        .await
    }

    async fn cleanup_failed_replacement(socket_path: &str, new_id: &str) -> Option<String> {
        let encoded_new_id =
            percent_encoding::utf8_percent_encode(new_id, percent_encoding::NON_ALPHANUMERIC)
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
            Ok((del_st, _)) if (200..300).contains(&del_st) || del_st == 404 => {
                tracing::info!(
                    component = "docker_updater",
                    stage = "cleanup_failed_replacement",
                    new_container_id = %new_id,
                    status = del_st,
                    "Removed failed replacement container before rollback"
                );
                None
            }
            Ok((del_st, del_body)) => {
                let body_text = String::from_utf8_lossy(&del_body).trim().to_string();
                tracing::error!(
                    component = "docker_updater",
                    stage = "cleanup_failed_replacement",
                    new_container_id = %new_id,
                    status = del_st,
                    body = %body_text,
                    "Failed to delete failed replacement container before rollback"
                );
                Some(format!(
                    "删除失败的新容器 {} 失败 (HTTP {}): {}",
                    new_id, del_st, body_text
                ))
            }
            Err(del_err) => {
                tracing::error!(
                    component = "docker_updater",
                    stage = "cleanup_failed_replacement",
                    new_container_id = %new_id,
                    error = %del_err,
                    "Failed to request deletion of failed replacement container before rollback"
                );
                Some(format!("删除失败的新容器 {} 请求失败: {}", new_id, del_err))
            }
        }
    }

    async fn cleanup_old_rollback_container(
        socket_path: &str,
        container_id: &str,
        encoded_id: &str,
        rollback_name: &str,
    ) {
        match docker_request(
            socket_path,
            "DELETE",
            &format!("/containers/{}?force=true", encoded_id),
            None,
            Duration::from_secs(15),
        )
        .await
        {
            Ok((del_st, _)) if (200..300).contains(&del_st) || del_st == 404 => {
                tracing::info!(
                    component = "docker_updater",
                    stage = "cleanup_old_container",
                    container_id = %container_id,
                    rollback_name = %rollback_name,
                    status = del_st,
                    "Removed old rollback container after cutover"
                );
            }
            Ok((del_st, del_body)) => {
                tracing::warn!(
                    component = "docker_updater",
                    stage = "cleanup_old_container",
                    container_id = %container_id,
                    rollback_name = %rollback_name,
                    status = del_st,
                    body = %String::from_utf8_lossy(&del_body).trim(),
                    "Failed to remove old rollback container after cutover; manual cleanup may be required"
                );
            }
            Err(del_err) => {
                tracing::warn!(
                    component = "docker_updater",
                    stage = "cleanup_old_container",
                    container_id = %container_id,
                    rollback_name = %rollback_name,
                    error = %del_err,
                    "Failed to request removal of old rollback container after cutover; manual cleanup may be required"
                );
            }
        }
    }

    enum StopVerifyError {
        PreStopOrStillRunning(anyhow::Error),
        PostStopInspectFailed(anyhow::Error),
    }

    struct RollbackTarget<'a> {
        container_id: &'a str,
        old_full_id: &'a str,
        encoded_id: &'a str,
        rollback_name: &'a str,
        orig_name: &'a str,
    }

    fn is_same_container_id(a: &str, b: &str) -> bool {
        let a = a.trim();
        let b = b.trim();
        if a.is_empty() || b.is_empty() {
            return false;
        }
        a == b || (a.len() >= 12 && b.starts_with(a)) || (b.len() >= 12 && a.starts_with(b))
    }

    async fn find_untracked_replacement_id(
        socket_path: &str,
        old_container_id: &str,
        orig_name: &str,
        encoded_orig: &str,
    ) -> Option<String> {
        let resp = match docker_request(
            socket_path,
            "GET",
            &format!("/containers/{}/json", encoded_orig),
            None,
            Duration::from_secs(10),
        )
        .await
        {
            Ok(resp) => resp,
            Err(err) => {
                tracing::warn!(
                    component = "docker_updater",
                    stage = "reconcile_untracked_replacement",
                    container_id = %old_container_id,
                    container_name = %orig_name,
                    error = %err,
                    "Failed to inspect original container name for untracked replacement"
                );
                return None;
            }
        };
        let (st, body) = resp;
        if st == 404 {
            return None;
        }
        if st != 200 {
            tracing::warn!(
                component = "docker_updater",
                stage = "reconcile_untracked_replacement",
                container_id = %old_container_id,
                container_name = %orig_name,
                status = st,
                body = %String::from_utf8_lossy(&body).trim(),
                "Unexpected status inspecting original container name for untracked replacement"
            );
            return None;
        }
        let Ok(inspect) = serde_json::from_slice::<Value>(&body) else {
            tracing::warn!(
                component = "docker_updater",
                stage = "reconcile_untracked_replacement",
                container_id = %old_container_id,
                container_name = %orig_name,
                "Failed to parse inspect JSON while checking for untracked replacement"
            );
            return None;
        };
        let found_id = inspect
            .get("Id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())?;
        if is_same_container_id(found_id, old_container_id) {
            return None;
        }
        tracing::warn!(
            component = "docker_updater",
            stage = "reconcile_untracked_replacement",
            container_id = %old_container_id,
            container_name = %orig_name,
            untracked_container_id = %found_id,
            "Found untracked replacement container holding original name; scheduling cleanup"
        );
        Some(found_id.to_string())
    }

    async fn is_replacement_healthy_for_reconcile(
        socket_path: &str,
        replacement_id: &str,
        orig_inspect: &Value,
        new_image: &str,
        timings: HelperTimings,
    ) -> bool {
        let target_image = new_image.trim();
        let config_image = orig_inspect
            .pointer("/Config/Image")
            .and_then(Value::as_str)
            .map(str::trim);
        let image_id = orig_inspect
            .get("Image")
            .and_then(Value::as_str)
            .map(str::trim);
        if config_image != Some(target_image) && image_id != Some(target_image) {
            return false;
        }

        let running = orig_inspect
            .pointer("/State/Running")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !running {
            return false;
        }

        let health_status = orig_inspect
            .pointer("/State/Health/Status")
            .and_then(Value::as_str)
            .unwrap_or("none");
        if health_status == "healthy" {
            return true;
        }
        if health_status == "unhealthy" {
            return false;
        }

        let encoded_replacement_id = percent_encoding::utf8_percent_encode(
            replacement_id,
            percent_encoding::NON_ALPHANUMERIC,
        )
        .to_string();
        let start_period_ns = orig_inspect
            .pointer("/Config/Healthcheck/StartPeriod")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        wait_for_container_healthy(
            socket_path,
            replacement_id,
            &encoded_replacement_id,
            start_period_ns,
            timings,
        )
        .await
        .is_ok()
    }

    async fn reconcile_rollback_container(
        socket_path: &str,
        target: &RollbackTarget<'_>,
        new_image: &str,
        timings: HelperTimings,
    ) -> Result<HelperOutcome> {
        let encoded_orig = percent_encoding::utf8_percent_encode(
            target.orig_name,
            percent_encoding::NON_ALPHANUMERIC,
        )
        .to_string();
        tracing::info!(
            component = "docker_updater",
            stage = "reconcile_rollback",
            container_id = %target.container_id,
            rollback_name = %target.rollback_name,
            container_name = %target.orig_name,
            target_image = %new_image,
            "Detected existing rollback container on re-entry; reconciling state"
        );

        let (orig_st, orig_body) = docker_request(
            socket_path,
            "GET",
            &format!("/containers/{}/json", encoded_orig),
            None,
            Duration::from_secs(15),
        )
        .await
        .context("重入恢复时检查原容器名称状态失败")?;

        let mut replacement_to_remove: Option<String> = None;
        if orig_st == 200 {
            let orig_inspect: Value = serde_json::from_slice(&orig_body)
                .context("重入恢复时解析原容器名称 inspect JSON 失败")?;
            let found_id = orig_inspect
                .get("Id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| anyhow!("重入恢复时原容器名称 inspect 缺少 Id"))?;

            if is_same_container_id(found_id, target.old_full_id)
                || is_same_container_id(found_id, target.container_id)
            {
                restart_stopped_container(socket_path, target.container_id, target.encoded_id)
                    .await?;
                tracing::info!(
                    component = "docker_updater",
                    stage = "reconcile_rollback",
                    container_id = %target.container_id,
                    recovery_state = "rolled_back",
                    "Original container already holds original name and is running"
                );
                return Ok(HelperOutcome::RecoveredRollback(
                    "重入恢复确认原容器已恢复运行".to_string(),
                ));
            }

            if is_replacement_healthy_for_reconcile(
                socket_path,
                found_id,
                &orig_inspect,
                new_image,
                timings,
            )
            .await
            {
                cleanup_old_rollback_container(
                    socket_path,
                    target.container_id,
                    target.encoded_id,
                    target.rollback_name,
                )
                .await;
                tracing::info!(
                    component = "docker_updater",
                    stage = "reconcile_rollback",
                    container_id = %target.container_id,
                    new_container_id = %found_id,
                    target_image = %new_image,
                    recovery_state = "cutover_completed",
                    "Healthy replacement already running on re-entry; cleaned up rollback container"
                );
                return Ok(HelperOutcome::Completed);
            }
            replacement_to_remove = Some(found_id.to_string());
        } else if orig_st != 404 {
            bail!(
                "重入恢复时检查原容器名称 {} 返回异常 (HTTP {}): {}",
                target.orig_name,
                orig_st,
                String::from_utf8_lossy(&orig_body).trim()
            );
        }

        let mut rollback_errors = Vec::new();
        if let Some(bad_id) = replacement_to_remove.as_deref() {
            if let Some(cleanup_err) = cleanup_failed_replacement(socket_path, bad_id).await {
                rollback_errors.push(cleanup_err);
            }
        }
        let outcome = rollback_old_container(
            socket_path,
            target.container_id,
            target.encoded_id,
            &encoded_orig,
        )
        .await;
        outcome.push_errors_into(&mut rollback_errors);
        if rollback_errors.is_empty() && outcome.is_ok() {
            tracing::warn!(
                component = "docker_updater",
                stage = "reconcile_rollback",
                container_id = %target.container_id,
                recovery_state = "rolled_back",
                "Re-entry rollback verified: original container renamed and restarted"
            );
            return Ok(HelperOutcome::RecoveredRollback(
                "重入恢复已自动回滚原容器".to_string(),
            ));
        }

        tracing::error!(
            component = "docker_updater",
            stage = "reconcile_rollback",
            container_id = %target.container_id,
            rename_ok = outcome.rename_error.is_none(),
            start_ok = outcome.start_error.is_none(),
            recovery_state = "rollback_failed",
            errors = %rollback_errors.join("; "),
            "Re-entry rollback failed; retrying if attempts remain"
        );
        bail!(
            "重入回滚原容器失败 (old_id={}): {}",
            target.container_id,
            rollback_errors.join("; ")
        );
    }

    pub(crate) async fn run_docker_self_update_helper_with_timings(
        socket_path: &str,
        container_id: &str,
        new_image: &str,
        timings: HelperTimings,
    ) -> Result<HelperOutcome> {
        tracing::info!(
            component = "docker_updater",
            stage = "inspect_target",
            container_id = %container_id,
            target_image = %new_image,
            "Inspecting target container before self-update"
        );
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
        let old_full_id = inspect
            .get("Id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(container_id);
        let current_name = inspect
            .get("Name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .trim_start_matches('/');
        if let Some(orig_name) = derive_original_name_from_rollback(current_name) {
            let target = RollbackTarget {
                container_id,
                old_full_id,
                encoded_id: &encoded_id,
                rollback_name: current_name,
                orig_name,
            };
            return reconcile_rollback_container(socket_path, &target, new_image, timings).await;
        }

        let plan = build_recreate_container_plan(&inspect, new_image)?;
        tracing::info!(
            component = "docker_updater",
            stage = "inspect_target",
            container_id = %container_id,
            container_name = %plan.container_name,
            secondary_networks = plan.secondary_networks.len(),
            "Built replacement container plan"
        );

        // Wait briefly so the HTTP response to the Web UI flushes before stopping the old container.
        if !timings.pre_stop_delay.is_zero() {
            tokio::time::sleep(timings.pre_stop_delay).await;
        }

        if let Err(stop_err) = stop_and_verify_container(
            socket_path,
            container_id,
            &encoded_id,
            timings.stop_inspect_timeout,
        )
        .await
        {
            match stop_err {
                StopVerifyError::PreStopOrStillRunning(err) => {
                    return Ok(HelperOutcome::Aborted(err.to_string()));
                }
                StopVerifyError::PostStopInspectFailed(inspect_err) => {
                    tracing::error!(
                        component = "docker_updater",
                        stage = "stop_old_container",
                        container_id = %container_id,
                        error = %inspect_err,
                        "Post-stop inspection failed; attempting to restart original container"
                    );
                    match restart_stopped_container(socket_path, container_id, &encoded_id).await {
                        Ok(()) => {
                            tracing::warn!(
                                component = "docker_updater",
                                stage = "stop_inspect_failure_recovery",
                                container_id = %container_id,
                                recovery_state = "old_container_restarted",
                                "Original container restarted after post-stop inspection failure"
                            );
                            return Ok(HelperOutcome::RecoveredRollback(format!(
                                "{}，已恢复原容器运行",
                                inspect_err
                            )));
                        }
                        Err(start_err) => {
                            tracing::error!(
                                component = "docker_updater",
                                stage = "stop_inspect_failure_recovery",
                                container_id = %container_id,
                                recovery_state = "old_container_stopped",
                                error = %start_err,
                                "Failed to restart original container after post-stop inspection failure; container remains stopped"
                            );
                            bail!("{}，且恢复原容器运行失败: {}", inspect_err, start_err);
                        }
                    }
                }
            }
        }

        let rollback_name = format!(
            "{}-rollback-{}",
            plan.container_name,
            uuid::Uuid::new_v4().simple()
        );
        let encoded_rb = percent_encoding::utf8_percent_encode(
            &rollback_name,
            percent_encoding::NON_ALPHANUMERIC,
        );
        tracing::info!(
            component = "docker_updater",
            stage = "rename_old_container",
            container_id = %container_id,
            rollback_name = %rollback_name,
            "Renaming stopped container to rollback name"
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
            tracing::error!(
                component = "docker_updater",
                stage = "rename_old_container",
                container_id = %container_id,
                rollback_name = %rollback_name,
                error = %ren_err,
                "Failed to rename old container; attempting to restart original container"
            );
            match restart_stopped_container(socket_path, container_id, &encoded_id).await {
                Ok(()) => {
                    tracing::warn!(
                        component = "docker_updater",
                        stage = "rename_failure_recovery",
                        container_id = %container_id,
                        recovery_state = "old_container_restarted",
                        "Original container restarted after rename failure"
                    );
                    return Ok(HelperOutcome::RecoveredRollback(format!(
                        "{}，已恢复原容器运行",
                        ren_err
                    )));
                }
                Err(start_err) => {
                    tracing::error!(
                        component = "docker_updater",
                        stage = "rename_failure_recovery",
                        container_id = %container_id,
                        recovery_state = "old_container_stopped",
                        error = %start_err,
                        "Failed to restart original container after rename failure; container remains stopped"
                    );
                    bail!("{}，且恢复原容器运行失败: {}", ren_err, start_err);
                }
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
            tracing::error!(
                component = "docker_updater",
                stage = "deploy_replacement",
                container_id = %container_id,
                new_container_id = ?created_new_id,
                error = %err,
                "Replacement container deployment failed; starting rollback"
            );
            let mut rollback_errors = Vec::new();
            let replacement_to_cleanup = match created_new_id.clone() {
                Some(new_id) => Some(new_id),
                None => {
                    find_untracked_replacement_id(
                        socket_path,
                        old_full_id,
                        &plan.container_name,
                        &encoded_orig,
                    )
                    .await
                }
            };
            if let Some(new_id) = replacement_to_cleanup.as_deref() {
                if let Some(cleanup_err) = cleanup_failed_replacement(socket_path, new_id).await {
                    rollback_errors.push(cleanup_err);
                }
            }
            let outcome =
                rollback_old_container(socket_path, container_id, &encoded_id, &encoded_orig).await;
            outcome.push_errors_into(&mut rollback_errors);
            if rollback_errors.is_empty() && outcome.is_ok() {
                tracing::warn!(
                    component = "docker_updater",
                    stage = "rollback_old_container",
                    container_id = %container_id,
                    recovery_state = "rolled_back",
                    "Rollback verified: original container renamed and restarted"
                );
                return Ok(HelperOutcome::RecoveredRollback(format!(
                    "{}，已自动回滚原容器",
                    err
                )));
            }
            tracing::error!(
                component = "docker_updater",
                stage = "rollback_old_container",
                container_id = %container_id,
                rename_ok = outcome.rename_error.is_none(),
                start_ok = outcome.start_error.is_none(),
                recovery_state = "rollback_failed",
                errors = %rollback_errors.join("; "),
                "Rollback failed; manual intervention may be required"
            );
            bail!(
                "{}，且自动回滚原容器失败 (old_id={}): {}",
                err,
                container_id,
                rollback_errors.join("; ")
            );
        }

        cleanup_old_rollback_container(socket_path, container_id, &encoded_id, &rollback_name)
            .await;
        tracing::info!(
            component = "docker_updater",
            stage = "complete",
            container_id = %container_id,
            new_container_id = ?created_new_id,
            target_image = %new_image,
            "Docker self-update cutover completed"
        );
        Ok(HelperOutcome::Completed)
    }

    async fn stop_and_verify_container(
        socket_path: &str,
        container_id: &str,
        encoded_id: &str,
        inspect_timeout: Duration,
    ) -> std::result::Result<(), StopVerifyError> {
        tracing::info!(
            component = "docker_updater",
            stage = "stop_old_container",
            container_id = %container_id,
            "Stopping old container"
        );
        let (stop_st, stop_body) = docker_request(
            socket_path,
            "POST",
            &format!("/containers/{}/stop?t=25", encoded_id),
            None,
            Duration::from_secs(40),
        )
        .await
        .context("停止旧容器请求失败")
        .map_err(StopVerifyError::PreStopOrStillRunning)?;
        if !(200..300).contains(&stop_st) && stop_st != 304 {
            return Err(StopVerifyError::PreStopOrStillRunning(anyhow!(
                "停止旧容器失败 (HTTP {}): {}",
                stop_st,
                String::from_utf8_lossy(&stop_body).trim()
            )));
        }

        let (inspect_st, inspect_body) = docker_request(
            socket_path,
            "GET",
            &format!("/containers/{}/json", encoded_id),
            None,
            inspect_timeout,
        )
        .await
        .context("停止后检查旧容器状态失败")
        .map_err(StopVerifyError::PostStopInspectFailed)?;
        if inspect_st != 200 {
            return Err(StopVerifyError::PostStopInspectFailed(anyhow!(
                "停止后检查旧容器状态返回异常 (HTTP {}): {}",
                inspect_st,
                String::from_utf8_lossy(&inspect_body).trim()
            )));
        }
        let state_json: Value = serde_json::from_slice(&inspect_body)
            .context("解析停止后旧容器状态 JSON 失败")
            .map_err(StopVerifyError::PostStopInspectFailed)?;
        let running = state_json
            .pointer("/State/Running")
            .and_then(Value::as_bool);
        match running {
            Some(false) => {}
            Some(true) => {
                return Err(StopVerifyError::PreStopOrStillRunning(anyhow!(
                    "停止旧容器后 State.Running 仍为 Some(true)，已中止更新以避免容器重复运行"
                )));
            }
            None => {
                return Err(StopVerifyError::PostStopInspectFailed(anyhow!(
                    "停止旧容器后 State.Running 仍为 None，无法确认旧容器状态"
                )));
            }
        }
        tracing::info!(
            component = "docker_updater",
            stage = "stop_old_container",
            container_id = %container_id,
            stop_status = stop_st,
            "Verified old container is stopped"
        );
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
            timings.create_timeout,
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
        tracing::info!(
            component = "docker_updater",
            stage = "create_new_container",
            container_name = %plan.container_name,
            new_container_id = %new_id,
            "Created replacement container"
        );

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
            tracing::info!(
                component = "docker_updater",
                stage = "connect_secondary_networks",
                new_container_id = %new_id,
                network = %attachment.network_name,
                "Connected replacement container to secondary network"
            );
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
        tracing::info!(
            component = "docker_updater",
            stage = "start_new_container",
            new_container_id = %new_id,
            status = s_st,
            "Started replacement container; polling health status"
        );

        let start_period_ns = plan
            .create_payload
            .pointer("/Healthcheck/StartPeriod")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        wait_for_container_healthy(
            socket_path,
            &new_id,
            &encoded_new_id,
            start_period_ns,
            timings,
        )
        .await
    }

    async fn wait_for_container_healthy(
        socket_path: &str,
        new_id: &str,
        encoded_new_id: &str,
        initial_start_period_ns: u64,
        timings: HelperTimings,
    ) -> Result<()> {
        // Verify the replacement container stays running and passes healthcheck when configured.
        // Extend polling up to MAX_HEALTH_POLL_BUDGET when Config.Healthcheck.StartPeriod is set
        // and the container remains running in the "starting" state.
        let required_running_checks = timings.no_healthcheck_consecutive_checks.max(1);
        let base_attempts = timings.health_max_attempts;
        let mut start_period_ns = initial_start_period_ns;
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
            tracing::error!(
                component = "docker_updater",
                stage = "health_check",
                new_container_id = %new_id,
                attempts = attempt,
                "Replacement container failed startup health verification"
            );
            bail!("新容器未通过启动健康检查");
        }
        tracing::info!(
            component = "docker_updater",
            stage = "health_check",
            new_container_id = %new_id,
            attempts = attempt,
            "Replacement container passed startup health verification"
        );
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

    async fn restart_stopped_container(
        socket_path: &str,
        container_id: &str,
        encoded_id: &str,
    ) -> Result<()> {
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
            let body_text = String::from_utf8_lossy(&body).trim().to_string();
            tracing::error!(
                component = "docker_updater",
                stage = "rollback_start",
                container_id = %container_id,
                status = st,
                body = %body_text,
                "Failed to restart original container"
            );
            bail!("启动原容器失败 (HTTP {}): {}", st, body_text);
        }
        tracing::info!(
            component = "docker_updater",
            stage = "rollback_start",
            container_id = %container_id,
            status = st,
            "Restarted original container"
        );
        Ok(())
    }

    async fn rollback_old_container(
        socket_path: &str,
        container_id: &str,
        encoded_old_id: &str,
        encoded_orig: &str,
    ) -> RollbackOutcome {
        let mut outcome = RollbackOutcome::default();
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
                let body_text = String::from_utf8_lossy(&body).trim().to_string();
                tracing::error!(
                    component = "docker_updater",
                    stage = "rollback_rename",
                    container_id = %container_id,
                    status = st,
                    body = %body_text,
                    "Failed to restore original container name during rollback"
                );
                outcome.rename_error =
                    Some(format!("恢复原容器名称失败 (HTTP {}): {}", st, body_text));
            }
            Err(err) => {
                tracing::error!(
                    component = "docker_updater",
                    stage = "rollback_rename",
                    container_id = %container_id,
                    error = %err,
                    "Failed to request container rename during rollback"
                );
                outcome.rename_error = Some(format!("恢复原容器名称请求失败: {}", err));
            }
            Ok((st, _)) => {
                tracing::info!(
                    component = "docker_updater",
                    stage = "rollback_rename",
                    container_id = %container_id,
                    status = st,
                    "Restored original container name during rollback"
                );
            }
        }

        if let Err(err) = restart_stopped_container(socket_path, container_id, encoded_old_id).await
        {
            outcome.start_error = Some(err.to_string());
        }

        outcome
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
        socket_path: &str,
        runtime: &DockerRuntimeInfo,
        target_image: &str,
    ) -> Result<DockerSelfUpdateOutcome> {
        let (outcome, _) = trigger_docker_socket_self_update_tracked_with_cancel(
            socket_path,
            runtime,
            target_image,
            None,
        )
        .await?;
        Ok(outcome)
    }

    pub(crate) async fn trigger_docker_socket_self_update_tracked_with_cancel(
        _socket_path: &str,
        _runtime: &DockerRuntimeInfo,
        _target_image: &str,
        _shutdown_rx: Option<tokio::sync::watch::Receiver<bool>>,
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
    ) -> Result<HelperOutcome> {
        bail!("当前平台不支持 Docker Unix Socket 自更新")
    }
}

pub use unix_impl::{
    is_running_in_docker, probe_docker_runtime, run_docker_self_update_helper,
    trigger_docker_socket_self_update,
};

pub(crate) use unix_impl::{
    inspect_helper_container_exited, trigger_docker_socket_self_update_tracked_with_cancel,
};

#[cfg(all(unix, test))]
pub(crate) use unix_impl::{
    docker_request, docker_request_with_limit, pull_image,
    run_docker_self_update_helper_with_timings, HelperTimings,
};

#[cfg(test)]
mod http_framing_tests {
    use super::*;
    use std::pin::Pin;
    use std::task::{Context as TaskContext, Poll};
    use tokio::io::{AsyncRead, BufReader, ReadBuf};

    struct PendingAfterSlice<'a> {
        data: &'a [u8],
        pos: usize,
        max_chunk: usize,
    }

    impl<'a> PendingAfterSlice<'a> {
        fn new(data: &'a [u8], max_chunk: usize) -> Self {
            Self {
                data,
                pos: 0,
                max_chunk: max_chunk.max(1),
            }
        }
    }

    impl AsyncRead for PendingAfterSlice<'_> {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _cx: &mut TaskContext<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            if self.pos >= self.data.len() {
                return Poll::Pending;
            }
            let remaining = self.data.len() - self.pos;
            let take = remaining.min(self.max_chunk).min(buf.remaining());
            buf.put_slice(&self.data[self.pos..self.pos + take]);
            self.pos += take;
            Poll::Ready(Ok(()))
        }
    }

    async fn read_streaming_without_eof(
        method: &str,
        raw: &[u8],
        max_chunk: usize,
    ) -> Result<(u16, Vec<u8>)> {
        let mut reader = BufReader::new(PendingAfterSlice::new(raw, max_chunk));
        let mut body = Vec::new();
        let status = read_http_response_streaming(&mut reader, method, |_status, chunk| {
            body.extend_from_slice(chunk);
            Ok(())
        })
        .await?;
        Ok((status, body))
    }

    #[tokio::test]
    async fn test_streaming_reader_completes_without_eof() {
        let complete = b"HTTP/1.1 201 Created\r\nContent-Length: 10\r\n\r\n{\"Id\":\"1\"}";
        let (st, body) = read_streaming_without_eof("POST", complete, 3)
            .await
            .expect("Content-Length response should finish without EOF");
        assert_eq!(st, 201);
        assert_eq!(body, b"{\"Id\":\"1\"}");

        let no_content = b"HTTP/1.1 204 No Content\r\n\r\n";
        let (st, body) = read_streaming_without_eof("POST", no_content, 1)
            .await
            .expect("204 response should finish without EOF");
        assert_eq!(st, 204);
        assert!(body.is_empty());

        let not_modified = b"HTTP/1.1 304 Not Modified\r\n\r\n";
        let (st, body) = read_streaming_without_eof("POST", not_modified, 1)
            .await
            .expect("304 response should finish without EOF");
        assert_eq!(st, 304);
        assert!(body.is_empty());

        let head_resp = b"HTTP/1.1 200 OK\r\nContent-Length: 1024\r\n\r\n";
        let (st, body) = read_streaming_without_eof("HEAD", head_resp, 2)
            .await
            .expect("HEAD response should finish without EOF");
        assert_eq!(st, 200);
        assert!(body.is_empty());

        let chunked_done =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\n\r\n";
        let (st, body) = read_streaming_without_eof("GET", chunked_done, 1)
            .await
            .expect("chunked response should finish without EOF");
        assert_eq!(st, 200);
        assert_eq!(body, b"ok");

        let chunked_with_trailers = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\nX-Trailer: done\r\n\r\n";
        let (st, body) = read_streaming_without_eof("GET", chunked_with_trailers, 2)
            .await
            .expect("chunked response with trailers should finish without EOF");
        assert_eq!(st, 200);
        assert_eq!(body, b"ok");
    }

    #[test]
    fn test_chunked_overflow_and_malformed_hex_rejected() {
        let wrap = |chunked_body: &[u8]| {
            let mut raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
            raw.extend_from_slice(chunked_body);
            raw
        };

        let huge_hex = wrap(b"ffffffffffffffffffffffff\r\nabc\r\n0\r\n\r\n");
        assert!(parse_http_response("GET", &huge_hex).is_err());

        let usize_max_hex = wrap(format!("{:x}\r\nabc\r\n0\r\n\r\n", usize::MAX).as_bytes());
        assert!(parse_http_response("GET", &usize_max_hex).is_err());

        let malformed_hex = wrap(b"zz\r\nok\r\n0\r\n\r\n");
        assert!(parse_http_response("GET", &malformed_hex).is_err());

        let signed_hex = wrap(b"+2\r\nok\r\n0\r\n\r\n");
        assert!(parse_http_response("GET", &signed_hex).is_err());

        let bad_chunk_terminator = wrap(b"2\r\nokXX0\r\n\r\n");
        assert!(parse_http_response("GET", &bad_chunk_terminator).is_err());

        let unterminated = wrap(b"2\r\nok\r\n");
        assert!(parse_http_response("GET", &unterminated).is_err());
    }

    #[test]
    fn test_chunked_extensions_and_trailers() {
        let wrap = |chunked_body: &[u8]| {
            let mut raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
            raw.extend_from_slice(chunked_body);
            raw
        };

        let with_ext =
            wrap(b"5;ext=foo;bar=1\r\nhello\r\n6;next\r\n world\r\n0;final=true\r\n\r\n");
        let (st, body) = parse_http_response("GET", &with_ext).unwrap();
        assert_eq!(st, 200);
        assert_eq!(body, b"hello world");

        let with_trailers =
            wrap(b"2\r\nok\r\n0\r\nX-Docker-Checksum: sha256:abc\r\nX-Extra: 1\r\n\r\n");
        let (st, body) = parse_http_response("GET", &with_trailers).unwrap();
        assert_eq!(st, 200);
        assert_eq!(body, b"ok");

        let incomplete_trailers = wrap(b"2\r\nok\r\n0\r\nX-Docker-Checksum: sha256:abc\r\n");
        assert!(parse_http_response("GET", &incomplete_trailers).is_err());

        let invalid_trailers = wrap(b"2\r\nok\r\n0\r\nmalformed-trailer-line\r\n\r\n");
        assert!(parse_http_response("GET", &invalid_trailers).is_err());
    }

    #[test]
    fn test_interim_1xx_and_head_and_content_length_and_eof_body() {
        let interim_only = b"HTTP/1.1 100 Continue\r\n\r\n";
        assert!(parse_http_response("POST", interim_only).is_err());

        let interim_then_ok =
            b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 102 Processing\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\ndone";
        let (status, body) = parse_http_response("POST", interim_then_ok).unwrap();
        assert_eq!(status, 200);
        assert_eq!(body, b"done");

        let head_resp = b"HTTP/1.1 200 OK\r\nContent-Length: 1024\r\n\r\n";
        let (head_status, head_body) = parse_http_response("HEAD", head_resp).unwrap();
        assert_eq!(head_status, 200);
        assert!(head_body.is_empty());

        let trailing_bytes = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhelloEXTRA_GARBAGE";
        let (st, truncated_body) = parse_http_response("GET", trailing_bytes).unwrap();
        assert_eq!(st, 200);
        assert_eq!(truncated_body, b"hello");

        let short_body = b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort";
        assert!(parse_http_response("GET", short_body).is_err());

        let eof_body = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nstream-until-eof";
        let (st, body) = parse_http_response("GET", eof_body).unwrap();
        assert_eq!(st, 200);
        assert_eq!(body, b"stream-until-eof");
    }

    #[tokio::test]
    async fn test_malformed_headers_and_size_caps() {
        let cases: &[&[u8]] = &[
            b"",
            b"INVALID 200 OK\r\n\r\n",
            b"HTTP/1.1 abc OK\r\n\r\n",
            b"HTTP/1.1 200 OK\nContent-Length: 0\n\n",
            b"HTTP/1.1 200 OK\r\nMalformedHeaderWithoutColon\r\n\r\n",
            b"HTTP/1.1 200 OK\r\n: empty-name\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: -1\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 4\r\n\r\nabcd",
        ];
        for raw in cases {
            assert!(
                parse_http_response("GET", raw).is_err(),
                "expected malformed response to fail: {:?}",
                String::from_utf8_lossy(raw)
            );
        }

        // Oversized header block must fail against MAX_HTTP_HEADER_BYTES.
        let mut huge_headers = b"HTTP/1.1 200 OK\r\n".to_vec();
        let line = format!("X-Pad: {}\r\n", "a".repeat(1000));
        while huge_headers.len() <= MAX_HTTP_HEADER_BYTES + 1024 {
            huge_headers.extend_from_slice(line.as_bytes());
        }
        huge_headers.extend_from_slice(b"\r\n");
        let err = parse_http_response("GET", &huge_headers)
            .expect_err("headers exceeding 64 KiB cap must fail");
        assert!(err.to_string().contains("maximum size limit"));

        // Oversized chunked trailers must also fail against MAX_HTTP_HEADER_BYTES.
        let mut huge_trailers =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n".to_vec();
        while huge_trailers.len() <= MAX_HTTP_HEADER_BYTES + 2048 {
            huge_trailers.extend_from_slice(line.as_bytes());
        }
        huge_trailers.extend_from_slice(b"\r\n");
        let err = parse_http_response("GET", &huge_trailers)
            .expect_err("trailers exceeding 64 KiB cap must fail");
        assert!(err.to_string().contains("maximum size limit"));

        // Sink callback can enforce an incremental body cap without reading the full stream.
        let body_stream = b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n";
        let mut raw = body_stream.to_vec();
        raw.extend_from_slice(&[b'x'; 100]);
        let mut cursor = std::io::Cursor::new(raw);
        let mut seen = 0usize;
        let err = read_http_response_streaming(&mut cursor, "GET", |_st, chunk| {
            seen += chunk.len();
            if seen > 32 {
                bail!("sink cap exceeded");
            }
            Ok(())
        })
        .await
        .expect_err("sink cap should abort streaming");
        assert!(err.to_string().contains("sink cap exceeded"));
    }

    #[test]
    fn test_pull_ndjson_scanner_split_lines_final_line_and_caps() {
        let mut scanner = PullNdjsonScanner::new(128);
        scanner
            .push(b"{\"status\":\"Pulling\"}\r\n{\"stat", "repo:tag")
            .unwrap();
        scanner
            .push(b"us\":\"Downloading\"}\n{\"status\":\"Done\"}", "repo:tag")
            .unwrap();
        scanner.finish("repo:tag").unwrap();

        let mut split_err = PullNdjsonScanner::new(128);
        split_err
            .push(b"{\"status\":\"ok\"}\n{\"err", "repo:tag")
            .unwrap();
        let err = split_err
            .push(b"or\":\"unauthorized\"}\n", "repo:tag")
            .expect_err("split error line must fail");
        assert!(err.to_string().contains("unauthorized"));

        let mut final_err = PullNdjsonScanner::new(128);
        final_err
            .push(b"{\"error\":\"manifest unknown\"}", "repo:tag")
            .unwrap();
        let err = final_err
            .finish("repo:tag")
            .expect_err("final line without newline containing error must fail");
        assert!(err.to_string().contains("manifest unknown"));

        let mut capped = PullNdjsonScanner::new(16);
        let err = capped
            .push(b"{\"status\":\"this line exceeds 16 bytes\"}", "repo:tag")
            .expect_err("oversized NDJSON line must fail");
        assert!(err.to_string().contains("16 字节限制"));
    }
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
