use anyhow::Result;
use strmflow::cli::CliArgs;

use super::logging::init_startup_logging;
use super::shutdown::{shutdown_runtime_bounded, SHUTDOWN_RUNTIME_TEARDOWN_BUFFER};

fn resolve_docker_update_params<'a>(
    args: &'a CliArgs,
    docker_socket_env: Option<&str>,
) -> Result<(&'a str, &'a str, String)> {
    let cid = args
        .container_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("--container-id is required for --docker-self-update"))?;
    let img = args
        .image
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("--image is required for --docker-self-update"))?;
    let sock = docker_socket_env
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(
            || strmflow::updater::docker::DEFAULT_DOCKER_SOCKET_PATH.to_string(),
            ToString::to_string,
        );
    Ok((cid, img, sock))
}

pub(crate) fn execute_docker_self_update_mode(
    runtime: tokio::runtime::Runtime,
    args: &CliArgs,
) -> Result<()> {
    let _log_filter_reloader = init_startup_logging(args.log_format, args.log_level.as_deref());

    let sock_env = std::env::var("STRMFLOW_DOCKER_SOCKET").ok();
    let (cid, img, sock) = resolve_docker_update_params(args, sock_env.as_deref())?;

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
                "StrmFlow docker self-update failed (original container recovered): {reason}"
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
            eprintln!("StrmFlow docker self-update aborted: {reason}");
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
            eprintln!("StrmFlow docker self-update helper failed: {err}");
        }
    }
    if exit_code != 0 {
        std::process::exit(exit_code);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::resolve_docker_update_params;
    use clap::{builder::Resettable, CommandFactory, FromArgMatches};
    use strmflow::cli::CliArgs;

    fn parse_cli_args(argv: &[&str]) -> CliArgs {
        let cmd = CliArgs::command().mut_args(|arg| arg.env(Resettable::Reset));
        let matches = cmd.try_get_matches_from(argv).expect("parse cli args");
        CliArgs::from_arg_matches(&matches).expect("convert cli args")
    }

    #[test]
    fn resolve_docker_update_params_rejects_missing_or_blank_container_id() {
        let missing = parse_cli_args(&["strmflow", "--docker-self-update", "--image", "img:v1"]);
        let err = resolve_docker_update_params(&missing, None).unwrap_err();
        assert!(err.to_string().contains("--container-id"));

        let blank = parse_cli_args(&[
            "strmflow",
            "--docker-self-update",
            "--container-id",
            "  \t ",
            "--image",
            "img:v1",
        ]);
        let err = resolve_docker_update_params(&blank, None).unwrap_err();
        assert!(err.to_string().contains("--container-id"));
    }

    #[test]
    fn resolve_docker_update_params_rejects_missing_or_blank_image() {
        let missing = parse_cli_args(&[
            "strmflow",
            "--docker-self-update",
            "--container-id",
            "cid-123",
        ]);
        let err = resolve_docker_update_params(&missing, None).unwrap_err();
        assert!(err.to_string().contains("--image"));

        let blank = parse_cli_args(&[
            "strmflow",
            "--docker-self-update",
            "--container-id",
            "cid-123",
            "--image",
            "   ",
        ]);
        let err = resolve_docker_update_params(&blank, None).unwrap_err();
        assert!(err.to_string().contains("--image"));
    }

    #[test]
    fn resolve_docker_update_params_uses_default_or_custom_socket() {
        let args = parse_cli_args(&[
            "strmflow",
            "--docker-self-update",
            "--container-id",
            "cid-123",
            "--image",
            "ghcr.io/ringopipe/strmflow:v1",
        ]);

        let (cid, img, sock) = resolve_docker_update_params(&args, None).unwrap();
        assert_eq!(cid, "cid-123");
        assert_eq!(img, "ghcr.io/ringopipe/strmflow:v1");
        assert_eq!(sock, strmflow::updater::docker::DEFAULT_DOCKER_SOCKET_PATH);

        let (_, _, sock_blank) = resolve_docker_update_params(&args, Some("  \t ")).unwrap();
        assert_eq!(
            sock_blank,
            strmflow::updater::docker::DEFAULT_DOCKER_SOCKET_PATH
        );

        let (_, _, sock_custom) =
            resolve_docker_update_params(&args, Some("/run/custom-docker.sock")).unwrap();
        assert_eq!(sock_custom, "/run/custom-docker.sock");
    }

    #[test]
    fn resolve_docker_update_params_trims_surrounding_whitespace() {
        let args = parse_cli_args(&[
            "strmflow",
            "--docker-self-update",
            "--container-id",
            "  cid-trim-1\t",
            "--image",
            "\n ghcr.io/ringopipe/strmflow:v2  ",
        ]);

        let (cid, img, sock) =
            resolve_docker_update_params(&args, Some("  /var/run/docker.sock\n")).unwrap();
        assert_eq!(cid, "cid-trim-1");
        assert_eq!(img, "ghcr.io/ringopipe/strmflow:v2");
        assert_eq!(sock, "/var/run/docker.sock");
    }

    #[test]
    fn helper_outcome_process_exit_codes_return_zero_for_ok_and_one_for_err() {
        use strmflow::updater::docker::HelperOutcome;

        assert_eq!(
            HelperOutcome::process_exit_code(&Ok(HelperOutcome::Completed)),
            0
        );
        assert_eq!(
            HelperOutcome::process_exit_code(&Ok(HelperOutcome::RecoveredRollback(
                "rollback".to_string()
            ))),
            0
        );
        assert_eq!(
            HelperOutcome::process_exit_code(&Ok(HelperOutcome::Aborted("aborted".to_string()))),
            0
        );
        assert_eq!(
            HelperOutcome::process_exit_code(&Err(anyhow::anyhow!("boom"))),
            1
        );
    }
}
