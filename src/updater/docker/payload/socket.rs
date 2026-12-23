use serde_json::Value;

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
