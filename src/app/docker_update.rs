use anyhow::Result;
use strmflow::cli::CliArgs;

use super::logging::init_startup_logging;
use super::shutdown::{shutdown_runtime_bounded, SHUTDOWN_RUNTIME_TEARDOWN_BUFFER};

pub(crate) fn execute_docker_self_update_mode(
    runtime: tokio::runtime::Runtime,
    args: &CliArgs,
) -> Result<()> {
    let _log_filter_reloader = init_startup_logging(args.log_format, args.log_level.as_deref());

    let cid = args
        .container_id
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| anyhow::anyhow!("--container-id is required for --docker-self-update"))?;
    let img = args
        .image
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| anyhow::anyhow!("--image is required for --docker-self-update"))?;
    let sock = std::env::var("STRMFLOW_DOCKER_SOCKET")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| strmflow::updater::docker::DEFAULT_DOCKER_SOCKET_PATH.to_string());

    tracing::info!(
        component = "docker_updater",
        stage = "helper_start",
        container_id = %cid,
        target_image = %img,
        socket_path = %sock,
        "Starting Docker self-update helper"
    );
    let res = runtime.block_on(strmflow::updater::docker::run_docker_self_update_helper(
        &sock, cid, img,
    ));
    let _ = shutdown_runtime_bounded(runtime, SHUTDOWN_RUNTIME_TEARDOWN_BUFFER, None);
    let exit_code = strmflow::updater::docker::HelperOutcome::process_exit_code(&res);
    match res {
        Ok(strmflow::updater::docker::HelperOutcome::Completed) => {}
        Ok(strmflow::updater::docker::HelperOutcome::RecoveredRollback(reason)) => {
            tracing::error!(
                component = "docker_updater",
                stage = "helper_recovered_rollback",
                container_id = %cid,
                target_image = %img,
                reason = %reason,
                "StrmFlow docker self-update failed; original container recovered"
            );
            eprintln!(
                "StrmFlow docker self-update failed (original container recovered): {}",
                reason
            );
        }
        Ok(strmflow::updater::docker::HelperOutcome::Aborted(reason)) => {
            tracing::error!(
                component = "docker_updater",
                stage = "helper_aborted",
                container_id = %cid,
                target_image = %img,
                reason = %reason,
                "StrmFlow docker self-update aborted before cutover"
            );
            eprintln!("StrmFlow docker self-update aborted: {}", reason);
        }
        Err(err) => {
            tracing::error!(
                component = "docker_updater",
                stage = "helper_failed",
                container_id = %cid,
                target_image = %img,
                error = %err,
                "StrmFlow docker self-update helper failed"
            );
            eprintln!("StrmFlow docker self-update helper failed: {}", err);
        }
    }
    if exit_code != 0 {
        std::process::exit(exit_code);
    }
    Ok(())
}
