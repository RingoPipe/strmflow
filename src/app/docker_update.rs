use anyhow::Result;
use std::time::Duration;
use strmflow::cli::CliArgs;

use super::logging::{init_startup_logging, redact_sensitive_text};
use super::shutdown::{shutdown_runtime_bounded, SHUTDOWN_RUNTIME_TEARDOWN_BUFFER};

const MAX_CONTAINER_ID_LEN: usize = 128;
const MAX_IMAGE_REF_LEN: usize = 512;
const MAX_DOCKER_SOCKET_LEN: usize = 512;
const DOCKER_SELF_UPDATE_HELPER_TIMEOUT: Duration = Duration::from_secs(10 * 60);

fn validate_container_id(cid: &str) -> Result<()> {
    if cid.len() > MAX_CONTAINER_ID_LEN {
        anyhow::bail!("--container-id exceeds maximum length of {MAX_CONTAINER_ID_LEN} characters");
    }
    let Some(first) = cid.chars().next() else {
        anyhow::bail!("--container-id is required for --docker-self-update");
    };
    if !first.is_ascii_alphanumeric()
        || !cid
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
    {
        anyhow::bail!("--container-id contains invalid characters");
    }
    Ok(())
}

fn validate_image_ref(img: &str) -> Result<()> {
    if img.len() > MAX_IMAGE_REF_LEN {
        anyhow::bail!("--image exceeds maximum length of {MAX_IMAGE_REF_LEN} characters");
    }
    if img.starts_with('-')
        || img.starts_with('/')
        || img
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '?' | '#' | '\\'))
    {
        anyhow::bail!("--image contains invalid characters");
    }
    Ok(())
}

fn validate_socket_path(sock: &str) -> Result<()> {
    if sock.len() > MAX_DOCKER_SOCKET_LEN {
        anyhow::bail!(
            "STRMFLOW_DOCKER_SOCKET exceeds maximum length of {MAX_DOCKER_SOCKET_LEN} characters"
        );
    }
    if sock.chars().any(char::is_control) {
        anyhow::bail!("STRMFLOW_DOCKER_SOCKET contains invalid control characters");
    }
    Ok(())
}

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
    validate_container_id(cid)?;

    let img = args
        .image
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("--image is required for --docker-self-update"))?;
    validate_image_ref(img)?;

    let sock = docker_socket_env
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(
            || strmflow::updater::docker::DEFAULT_DOCKER_SOCKET_PATH.to_string(),
            ToString::to_string,
        );
    validate_socket_path(&sock)?;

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
    let res = runtime.block_on(async {
        tokio::time::timeout(
            DOCKER_SELF_UPDATE_HELPER_TIMEOUT,
            strmflow::updater::docker::run_docker_self_update_helper(&sock, cid, img),
        )
        .await
        .unwrap_or_else(|_| {
            Err(anyhow::anyhow!(
                "Docker self-update helper timed out after {}s",
                DOCKER_SELF_UPDATE_HELPER_TIMEOUT.as_secs()
            ))
        })
    });
    let _ = shutdown_runtime_bounded(runtime, SHUTDOWN_RUNTIME_TEARDOWN_BUFFER, None);
    let exit_code = strmflow::updater::docker::HelperOutcome::process_exit_code(&res);
    match res {
        Ok(strmflow::updater::docker::HelperOutcome::Completed) => {}
        Ok(strmflow::updater::docker::HelperOutcome::RecoveredRollback(reason)) => {
            let safe_reason = redact_sensitive_text(&reason);
            tracing::error!(
                component = "docker_updater",
                stage = "helper_recovered_rollback",
                container_id = %cid,
                target_image = %img,
                reason = %safe_reason,
                "StrmFlow docker self-update failed; original container recovered"
            );
            eprintln!(
                "StrmFlow docker self-update failed (original container recovered): {safe_reason}"
            );
        }
        Ok(strmflow::updater::docker::HelperOutcome::Aborted(reason)) => {
            let safe_reason = redact_sensitive_text(&reason);
            tracing::error!(
                component = "docker_updater",
                stage = "helper_aborted",
                container_id = %cid,
                target_image = %img,
                reason = %safe_reason,
                "StrmFlow docker self-update aborted before cutover"
            );
            eprintln!("StrmFlow docker self-update aborted: {safe_reason}");
        }
        Err(err) => {
            let safe_err = redact_sensitive_text(&err.to_string());
            tracing::error!(
                component = "docker_updater",
                stage = "helper_failed",
                container_id = %cid,
                target_image = %img,
                error = %safe_err,
                "StrmFlow docker self-update helper failed"
            );
            eprintln!("StrmFlow docker self-update helper failed: {safe_err}");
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

    #[test]
    fn resolve_docker_update_params_rejects_unsafe_container_id_image_and_socket() {
        for bad_cid in [
            "../images/json",
            "cid?force=1",
            "cid/sub",
            "cid with space",
            "-leading-dash",
            ".dot",
            "cid\nheader: bad",
            &"a".repeat(129),
        ] {
            let cid_arg = format!("--container-id={bad_cid}");
            let args = parse_cli_args(&[
                "strmflow",
                "--docker-self-update",
                &cid_arg,
                "--image=ghcr.io/ringopipe/strmflow:v1",
            ]);
            assert!(
                resolve_docker_update_params(&args, None).is_err(),
                "expected invalid container_id {bad_cid:?} to fail"
            );
        }

        for bad_img in [
            "-flag-image",
            "/leading/slash:v1",
            "ghcr.io/ringopipe/strmflow:v1?query=1",
            "ghcr.io/ringopipe/strmflow:v1#frag",
            "ghcr.io/ringopipe/strmflow:v1 bad",
            "ghcr.io/ringopipe/strmflow:v1\r\nInjected",
            &format!("ghcr.io/ringopipe/{}", "x".repeat(512)),
        ] {
            let img_arg = format!("--image={bad_img}");
            let args = parse_cli_args(&[
                "strmflow",
                "--docker-self-update",
                "--container-id=cid-123",
                &img_arg,
            ]);
            assert!(
                resolve_docker_update_params(&args, None).is_err(),
                "expected invalid image {bad_img:?} to fail"
            );
        }

        let valid_args = parse_cli_args(&[
            "strmflow",
            "--docker-self-update",
            "--container-id",
            "cid_123.ok-1",
            "--image",
            "ghcr.io/ringopipe/strmflow:v1@sha256:abcdef0123456789",
        ]);
        assert!(resolve_docker_update_params(&valid_args, None).is_ok());

        for bad_sock in [
            "/var/run/docker.sock\nInjected",
            "/var/run/\0docker.sock",
            &format!("/{}", "a".repeat(513)),
        ] {
            assert!(
                resolve_docker_update_params(&valid_args, Some(bad_sock)).is_err(),
                "expected invalid socket {bad_sock:?} to fail"
            );
        }
    }
}
