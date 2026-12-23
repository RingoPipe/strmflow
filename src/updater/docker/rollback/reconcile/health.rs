use crate::updater::docker::helper::{wait_for_container_healthy, HelperTimings};
use serde_json::Value;

fn matches_target_image(orig_inspect: &Value, new_image: &str) -> bool {
    let target_image = new_image.trim();
    let config_image = orig_inspect
        .pointer("/Config/Image")
        .and_then(Value::as_str)
        .map(str::trim);
    let image_id = orig_inspect
        .get("Image")
        .and_then(Value::as_str)
        .map(str::trim);
    config_image == Some(target_image) || image_id == Some(target_image)
}

fn evaluate_static_health(orig_inspect: &Value) -> Option<bool> {
    let running = orig_inspect
        .pointer("/State/Running")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !running {
        return Some(false);
    }

    let health_status = orig_inspect
        .pointer("/State/Health/Status")
        .and_then(Value::as_str)
        .unwrap_or("none");
    if health_status == "healthy" {
        return Some(true);
    }
    if health_status == "unhealthy" {
        return Some(false);
    }
    None
}

pub(super) async fn is_replacement_healthy_for_reconcile(
    socket_path: &str,
    replacement_id: &str,
    orig_inspect: &Value,
    new_image: &str,
    timings: HelperTimings,
) -> bool {
    if !matches_target_image(orig_inspect, new_image) {
        return false;
    }
    if let Some(healthy) = evaluate_static_health(orig_inspect) {
        return healthy;
    }

    let encoded_replacement_id =
        percent_encoding::utf8_percent_encode(replacement_id, percent_encoding::NON_ALPHANUMERIC)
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

#[cfg(test)]
mod tests {
    use super::{evaluate_static_health, matches_target_image};
    use serde_json::json;

    #[test]
    fn matches_target_image_checks_config_image_and_image_id() {
        let by_config = json!({
            "Config": { "Image": " ghcr.io/ringopipe/strmflow:v1.2.3 " },
            "Image": "sha256:aaa"
        });
        assert!(matches_target_image(
            &by_config,
            "ghcr.io/ringopipe/strmflow:v1.2.3"
        ));
        assert!(matches_target_image(&by_config, "sha256:aaa"));
        assert!(!matches_target_image(
            &by_config,
            "ghcr.io/ringopipe/strmflow:v1.2.2"
        ));
    }

    #[test]
    fn evaluate_static_health_distinguishes_terminal_and_pending_states() {
        assert_eq!(
            evaluate_static_health(&json!({ "State": { "Running": false } })),
            Some(false)
        );
        assert_eq!(
            evaluate_static_health(&json!({
                "State": { "Running": true, "Health": { "Status": "healthy" } }
            })),
            Some(true)
        );
        assert_eq!(
            evaluate_static_health(&json!({
                "State": { "Running": true, "Health": { "Status": "unhealthy" } }
            })),
            Some(false)
        );
        assert_eq!(
            evaluate_static_health(&json!({
                "State": { "Running": true, "Health": { "Status": "starting" } }
            })),
            None
        );
        assert_eq!(
            evaluate_static_health(&json!({ "State": { "Running": true } })),
            None
        );
    }
}
