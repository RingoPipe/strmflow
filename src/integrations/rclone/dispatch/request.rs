use super::super::super::http::{
    join_url, send_measured_with_retry, CancelSignal, IntegrationTarget, ResiliencePolicy,
};
use super::super::super::IntegrationDispatcher;
use super::response::{handle_dir_refresh_result, DirRefreshOutcome};
use crate::job_control::JobControl;
use serde_json::json;

pub(super) struct RcloneDirRequest<'a> {
    pub(super) dispatcher: &'a IntegrationDispatcher,
    pub(super) url: &'a str,
    pub(super) timeout: std::time::Duration,
    pub(super) target_name: &'a str,
    pub(super) username: &'a str,
    pub(super) password: &'a str,
    pub(super) sync_mode: bool,
    pub(super) ctrl: Option<&'a JobControl>,
}

pub(super) fn build_rclone_refresh_url(host: &str, endpoint: &str, sync_mode: bool) -> String {
    let ep = if endpoint.trim().is_empty() {
        "/vfs/refresh"
    } else {
        endpoint.trim()
    };
    let base_ep = join_url(host, ep);
    if sync_mode || base_ep.contains("_async=") {
        base_ep
    } else if base_ep.contains('?') {
        format!("{}&_async=true", base_ep)
    } else {
        format!("{}?_async=true", base_ep)
    }
}

pub(super) async fn refresh_single_rclone_dir(
    ctx: &RcloneDirRequest<'_>,
    dir: String,
    recursive: bool,
) -> DirRefreshOutcome {
    let payload = json!({
        "dir": dir,
        "recursive": if recursive { "true" } else { "false" }
    });
    let mut cancel = CancelSignal::from_dispatcher(ctx.dispatcher, ctx.ctrl);
    let send_res = send_measured_with_retry(
        ctx.dispatcher,
        IntegrationTarget::Rclone,
        ctx.url,
        ResiliencePolicy::rclone_default(),
        &mut cancel,
        || {
            let mut req = ctx
                .dispatcher
                .lan_client
                .post(ctx.url)
                .timeout(ctx.timeout)
                .json(&payload);
            if !ctx.username.is_empty() {
                req = req.basic_auth(ctx.username, Some(ctx.password));
            }
            req
        },
    )
    .await;

    handle_dir_refresh_result(ctx, &dir, recursive, send_res).await
}
