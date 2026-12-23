use crate::updater::docker::socket::docker_request;
use serde_json::Value;
use std::time::Duration;

pub(super) fn is_same_container_id(a: &str, b: &str) -> bool {
    let a = a.trim();
    let b = b.trim();
    if a.is_empty() || b.is_empty() {
        return false;
    }
    a == b || (a.len() >= 12 && b.starts_with(a)) || (b.len() >= 12 && a.starts_with(b))
}

pub(super) fn extract_container_id(inspect: &Value) -> Option<&str> {
    inspect
        .get("Id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub(in crate::updater::docker) async fn find_untracked_replacement_id(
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
    let found_id = extract_container_id(&inspect)?;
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

#[cfg(test)]
mod tests {
    use super::{extract_container_id, is_same_container_id};
    use serde_json::json;

    #[test]
    fn is_same_container_id_handles_exact_short_and_blank_inputs() {
        let full = "0123456789abcdef0123456789abcdef";
        assert!(is_same_container_id(full, full));
        assert!(is_same_container_id("0123456789ab", full));
        assert!(is_same_container_id(full, " 0123456789ab "));
        assert!(!is_same_container_id("0123456789a", full));
        assert!(!is_same_container_id("", full));
        assert!(!is_same_container_id(full, "   "));
        assert!(!is_same_container_id("ffffffffffff", full));
    }

    #[test]
    fn extract_container_id_trims_and_rejects_missing_or_blank() {
        assert_eq!(
            extract_container_id(&json!({ "Id": "  abc123456789  " })),
            Some("abc123456789")
        );
        assert_eq!(extract_container_id(&json!({ "Id": "   " })), None);
        assert_eq!(extract_container_id(&json!({ "Id": 42 })), None);
        assert_eq!(extract_container_id(&json!({})), None);
    }
}
