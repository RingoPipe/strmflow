#[cfg(any(unix, test))]
use anyhow::Context;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

pub const DEFAULT_DOCKER_SOCKET_PATH: &str = "/var/run/docker.sock";

#[derive(Debug, Clone)]
pub struct DockerRuntimeInfo {
    pub container_id: String,
    pub container_name: String,
    pub current_image: String,
    pub current_image_id: String,
    pub compose_project: Option<String>,
}

/// Decodes an HTTP/1.1 `Transfer-Encoding: chunked` body into raw bytes.
#[cfg(any(unix, test))]
pub(crate) fn decode_chunked_body(raw: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < raw.len() {
        let Some(rel_end) = raw[pos..].windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let size_line = std::str::from_utf8(&raw[pos..pos + rel_end])
            .context("invalid UTF-8 in HTTP chunk size")?
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        let chunk_len = usize::from_str_radix(size_line, 16)
            .with_context(|| format!("invalid hex chunk size '{}'", size_line))?;
        pos += rel_end + 2;
        if chunk_len == 0 {
            break;
        }
        if pos + chunk_len > raw.len() {
            out.extend_from_slice(&raw[pos..]);
            break;
        }
        out.extend_from_slice(&raw[pos..pos + chunk_len]);
        pos += chunk_len;
        if raw.get(pos..pos + 2) == Some(b"\r\n") {
            pos += 2;
        }
    }
    Ok(out)
}

#[cfg(any(unix, test))]
pub(crate) fn is_chunked_body_complete(raw: &[u8]) -> bool {
    let mut pos = 0usize;
    while pos < raw.len() {
        let Some(rel_end) = raw[pos..].windows(2).position(|w| w == b"\r\n") else {
            return false;
        };
        let Ok(size_str) = std::str::from_utf8(&raw[pos..pos + rel_end]) else {
            return false;
        };
        let size_token = size_str.split(';').next().unwrap_or("").trim();
        let Ok(chunk_len) = usize::from_str_radix(size_token, 16) else {
            return false;
        };
        pos += rel_end + 2;
        if chunk_len == 0 {
            return raw.get(pos..pos + 2) == Some(b"\r\n")
                || raw[pos..].windows(4).any(|w| w == b"\r\n\r\n");
        }
        if pos + chunk_len + 2 > raw.len() {
            return false;
        }
        pos += chunk_len + 2;
    }
    false
}

/// Returns true as soon as a complete HTTP/1.1 response has been buffered,
/// avoiding deadlocks when Docker Engine or a socket proxy keeps the stream open.
#[cfg(any(unix, test))]
pub(crate) fn http_response_is_complete(raw: &[u8]) -> bool {
    let Some(header_end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        return false;
    };
    let Ok(header_text) = std::str::from_utf8(&raw[..header_end]) else {
        return false;
    };
    let body = &raw[header_end + 4..];
    let mut lines = header_text.lines();
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    if status == 204 || status == 304 || (100..200).contains(&status) {
        return true;
    }
    let mut content_length: Option<usize> = None;
    let mut is_chunked = false;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse::<usize>().ok();
            } else if k.trim().eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
            {
                is_chunked = true;
            }
        }
    }
    if is_chunked {
        return is_chunked_body_complete(body);
    }
    if let Some(expected) = content_length {
        return body.len() >= expected;
    }
    false
}

/// Parses a raw HTTP/1.1 response (status code + body), supporting both `Content-Length`
/// and `Transfer-Encoding: chunked`.
#[cfg(any(unix, test))]
pub(crate) fn parse_http_response(raw: &[u8]) -> Result<(u16, Vec<u8>)> {
    let header_end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| anyhow!("malformed HTTP response from Docker Engine"))?;
    let header_bytes = &raw[..header_end];
    let body_bytes = &raw[header_end + 4..];
    let header_text =
        std::str::from_utf8(header_bytes).context("invalid UTF-8 in Docker HTTP response")?;

    let mut lines = header_text.lines();
    let status_line = lines
        .next()
        .ok_or_else(|| anyhow!("missing HTTP status line from Docker Engine"))?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| anyhow!("missing HTTP status code in '{}'", status_line))?
        .parse()
        .with_context(|| format!("invalid HTTP status code in '{}'", status_line))?;

    let mut is_chunked = false;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
            {
                is_chunked = true;
            }
        }
    }

    let body = if is_chunked {
        decode_chunked_body(body_bytes)?
    } else {
        body_bytes.to_vec()
    };
    Ok((status, body))
}

/// Builds a Docker `POST /containers/create` JSON body from a `GET /containers/{id}/json`
/// inspect response while swapping `Config.Image` to `new_image`.
///
/// Preserves binds/mounts, env vars, ports, restart policy, healthcheck, log config,
/// Compose/Dockge labels, `network_mode: host`, and static IPAM addresses on user networks.
pub fn build_recreate_container_payload(
    inspect: &Value,
    new_image: &str,
) -> Result<(String, Value)> {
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
    if let (Some(id), Some(hostname)) = (
        inspect.get("Id").and_then(Value::as_str),
        config.get("Hostname").and_then(Value::as_str),
    ) {
        if !hostname.is_empty() && id.starts_with(hostname) {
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

    let is_special_net = matches!(network_mode.as_str(), "host" | "none")
        || network_mode.starts_with("container:")
        || network_mode.starts_with("service:");
    if !is_special_net {
        if let Some(networks) = inspect
            .pointer("/NetworkSettings/Networks")
            .and_then(Value::as_object)
        {
            let mut endpoints = serde_json::Map::new();
            for (net_name, net_val) in networks {
                let mut ep = serde_json::Map::new();
                if let Some(ipam) = net_val.get("IPAMConfig").filter(|v| !v.is_null()) {
                    ep.insert("IPAMConfig".to_string(), ipam.clone());
                }
                if let Some(aliases) = net_val.get("Aliases").and_then(Value::as_array) {
                    let prev_id = inspect.get("Id").and_then(Value::as_str).unwrap_or("");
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
                endpoints.insert(net_name.clone(), Value::Object(ep));
            }
            if !endpoints.is_empty() {
                payload.insert(
                    "NetworkingConfig".to_string(),
                    json!({ "EndpointsConfig": endpoints }),
                );
            }
        }
    }

    Ok((raw_name.to_string(), Value::Object(payload)))
}

#[cfg(unix)]
mod unix_impl {
    use super::*;
    use std::path::Path;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UnixStream;

    pub async fn docker_request(
        socket_path: &str,
        method: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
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
                    break;
                }
                resp_buf.extend_from_slice(&chunk[..n]);
                if http_response_is_complete(&resp_buf) {
                    break;
                }
            }
            parse_http_response(&resp_buf)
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
            if !container_id.is_empty() {
                return Some(DockerRuntimeInfo {
                    container_id,
                    container_name,
                    current_image,
                    current_image_id,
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
        let (status, body) = docker_request(
            socket_path,
            "POST",
            &pull_path,
            None,
            Duration::from_secs(300),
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
    ) -> Result<String> {
        let pulled_image_id = pull_image(socket_path, target_image).await?;
        if !pulled_image_id.is_empty()
            && pulled_image_id == runtime.current_image_id
            && target_image == runtime.current_image
        {
            return Ok(format!("当前容器已是最新镜像 ({})", target_image));
        }

        if let Ok((list_st, list_body)) = docker_request(
            socket_path,
            "GET",
            "/containers/json",
            None,
            Duration::from_secs(10),
        )
        .await
        {
            if list_st == 200 {
                if let Ok(Value::Array(items)) = serde_json::from_slice::<Value>(&list_body) {
                    let has_active_helper = items.iter().any(|item| {
                        item.get("Names")
                            .and_then(Value::as_array)
                            .is_some_and(|names| {
                                names.iter().any(|n| {
                                    n.as_str().is_some_and(|s| {
                                        s.trim_start_matches('/').starts_with("strmflow-updater-")
                                    })
                                })
                            })
                    });
                    if has_active_helper {
                        bail!("上一次自更新助手仍在收尾健康检查，请等待约 15-30 秒后再触发");
                    }
                }
            }
        }

        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let helper_name = format!("strmflow-updater-{}", ts);
        let helper_payload = json!({
            "Image": target_image,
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
                "Binds": [format!("{}:{}", socket_path, DEFAULT_DOCKER_SOCKET_PATH)]
            }
        });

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
            .ok_or_else(|| anyhow!("Docker 创建辅助容器未返回 Id"))?;

        let (start_st, start_body) = docker_request(
            socket_path,
            "POST",
            &format!("/containers/{}/start", helper_id),
            None,
            Duration::from_secs(30),
        )
        .await?;
        if !(200..300).contains(&start_st) {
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

        Ok(format!(
            "已拉取镜像 {} 并启动热切换助手，容器即将重启更新（约 10-20 秒后自动恢复）",
            target_image
        ))
    }

    pub async fn run_docker_self_update_helper(
        socket_path: &str,
        container_id: &str,
        new_image: &str,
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
        let (orig_name, recreate_payload) = build_recreate_container_payload(&inspect, new_image)?;

        // Wait briefly so the HTTP response to the Web UI flushes before stopping the old container.
        tokio::time::sleep(Duration::from_millis(1200)).await;

        let _ = docker_request(
            socket_path,
            "POST",
            &format!("/containers/{}/stop?t=25", encoded_id),
            None,
            Duration::from_secs(40),
        )
        .await;

        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let rollback_name = format!("{}-rollback-{}", orig_name, ts);
        let encoded_rb = percent_encoding::utf8_percent_encode(
            &rollback_name,
            percent_encoding::NON_ALPHANUMERIC,
        );
        let (ren_st, ren_body) = docker_request(
            socket_path,
            "POST",
            &format!("/containers/{}/rename?name={}", encoded_id, encoded_rb),
            None,
            Duration::from_secs(15),
        )
        .await?;
        if !(200..300).contains(&ren_st) {
            let _ = docker_request(
                socket_path,
                "POST",
                &format!("/containers/{}/start", encoded_id),
                None,
                Duration::from_secs(20),
            )
            .await;
            bail!(
                "重命名旧容器失败，已尝试恢复原容器 (HTTP {}): {}",
                ren_st,
                String::from_utf8_lossy(&ren_body).trim()
            );
        }

        let encoded_orig =
            percent_encoding::utf8_percent_encode(&orig_name, percent_encoding::NON_ALPHANUMERIC)
                .to_string();
        let create_res = docker_request(
            socket_path,
            "POST",
            &format!("/containers/create?name={}", encoded_orig),
            Some(&recreate_payload),
            Duration::from_secs(30),
        )
        .await;

        let new_id = match create_res {
            Ok((c_st, c_body)) if (200..300).contains(&c_st) => {
                let v: Value = serde_json::from_slice(&c_body)?;
                v.get("Id")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .ok_or_else(|| anyhow!("创建新容器未返回 Id"))?
            }
            other => {
                rollback_old_container(socket_path, &encoded_id, &encoded_orig).await;
                bail!("创建新容器失败，已回滚原容器: {:?}", other);
            }
        };

        let start_res = docker_request(
            socket_path,
            "POST",
            &format!("/containers/{}/start", new_id),
            None,
            Duration::from_secs(30),
        )
        .await;
        if !matches!(start_res, Ok((s_st, _)) if (200..300).contains(&s_st)) {
            let _ = docker_request(
                socket_path,
                "DELETE",
                &format!("/containers/{}?force=true", new_id),
                None,
                Duration::from_secs(15),
            )
            .await;
            rollback_old_container(socket_path, &encoded_id, &encoded_orig).await;
            bail!("启动新容器失败，已自动回滚原容器: {:?}", start_res);
        }

        // Verify the replacement container stays running and passes healthcheck when configured.
        // Wait up to 60s so containers with HEALTHCHECK --interval=30s always complete a probe.
        let mut healthy = false;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let Ok((i_st, i_body)) = docker_request(
                socket_path,
                "GET",
                &format!("/containers/{}/json", new_id),
                None,
                Duration::from_secs(10),
            )
            .await
            else {
                continue;
            };
            if i_st != 200 {
                continue;
            }
            let Ok(v) = serde_json::from_slice::<Value>(&i_body) else {
                continue;
            };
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
            if health_status == "healthy" || health_status == "none" {
                healthy = true;
                break;
            }
            if health_status == "unhealthy" {
                break;
            }
        }

        if !healthy {
            let _ = docker_request(
                socket_path,
                "DELETE",
                &format!("/containers/{}?force=true", new_id),
                None,
                Duration::from_secs(15),
            )
            .await;
            rollback_old_container(socket_path, &encoded_id, &encoded_orig).await;
            bail!("新容器未通过启动健康检查，已自动回滚原容器");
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

    async fn rollback_old_container(socket_path: &str, encoded_old_id: &str, encoded_orig: &str) {
        let _ = docker_request(
            socket_path,
            "POST",
            &format!(
                "/containers/{}/rename?name={}",
                encoded_old_id, encoded_orig
            ),
            None,
            Duration::from_secs(15),
        )
        .await;
        let _ = docker_request(
            socket_path,
            "POST",
            &format!("/containers/{}/start", encoded_old_id),
            None,
            Duration::from_secs(20),
        )
        .await;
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
    ) -> Result<String> {
        bail!("当前平台不支持 Docker Unix Socket 自更新")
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

#[cfg(test)]
mod http_framing_tests {
    use super::*;

    #[test]
    fn test_http_response_is_complete_without_eof() {
        let partial = b"HTTP/1.1 201 Created\r\nContent-Length: 10\r\n\r\n{\"Id\":\"1";
        assert!(!http_response_is_complete(partial));

        let complete = b"HTTP/1.1 201 Created\r\nContent-Length: 10\r\n\r\n{\"Id\":\"1\"}";
        assert!(http_response_is_complete(complete));

        let no_content = b"HTTP/1.1 204 No Content\r\n\r\n";
        assert!(http_response_is_complete(no_content));

        let chunked_partial = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n";
        assert!(!http_response_is_complete(chunked_partial));

        let chunked_done =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\n\r\n";
        assert!(http_response_is_complete(chunked_done));
    }
}
