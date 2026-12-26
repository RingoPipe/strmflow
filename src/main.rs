#![warn(clippy::too_many_lines)]

mod app;

use anyhow::Result;
use clap::Parser;
use std::ffi::OsString;
use strmflow::cli::CliArgs;
use strmflow::engine::ShutdownReason;

use app::docker_update::execute_docker_self_update_mode;
use app::healthcheck::execute_healthcheck_mode;
use app::server::run_server;
use app::shutdown::{
    compute_runtime_teardown_grace, shutdown_runtime_bounded, SHUTDOWN_DRAIN_TIMEOUT,
    SHUTDOWN_RUNTIME_TEARDOWN_BUFFER,
};

fn main() -> Result<()> {
    let args = CliArgs::parse();
    args.validate()?;

    if args.healthcheck {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        return execute_healthcheck_mode(runtime, &args.listen);
    }

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    if args.docker_self_update {
        return execute_docker_self_update_mode(runtime, &args);
    }

    let raw_args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let canonical_exe = strmflow::updater::binary::resolve_canonical_current_exe();
    let startup_exe = canonical_exe.as_ref().ok().cloned();
    let run_result = runtime.block_on(run_server(args, startup_exe));
    match run_result {
        Ok(exit) => {
            let grace = compute_runtime_teardown_grace(
                exit.shutdown_started_at,
                std::time::Instant::now(),
                SHUTDOWN_DRAIN_TIMEOUT,
                SHUTDOWN_RUNTIME_TEARDOWN_BUFFER,
            );
            if !shutdown_runtime_bounded(runtime, grace, Some(exit.report)) {
                eprintln!(
                    "StrmFlow runtime teardown reached grace cap ({}ms) with stalled tasks; proceeding with exit",
                    grace.as_millis()
                );
            }
            if exit.reason == ShutdownReason::UpdateRestart {
                match canonical_exe {
                    Ok(exe_path) => {
                        if let Err(err) =
                            strmflow::updater::binary::perform_self_restart(&exe_path, &raw_args)
                        {
                            eprintln!("StrmFlow self-restart failed: {}", err);
                            std::process::exit(1);
                        }
                    }
                    Err(err) => {
                        eprintln!(
                            "StrmFlow self-restart failed: unable to resolve executable path: {}",
                            err
                        );
                        std::process::exit(1);
                    }
                }
            }
            Ok(())
        }
        Err(err) => {
            if !shutdown_runtime_bounded(runtime, SHUTDOWN_RUNTIME_TEARDOWN_BUFFER, None) {
                eprintln!(
                    "StrmFlow runtime teardown reached grace cap ({}ms) after server error",
                    SHUTDOWN_RUNTIME_TEARDOWN_BUFFER.as_millis()
                );
            }
            Err(err)
        }
    }
}

#[cfg(test)]
#[path = "unit_tests/main.rs"]
#[allow(clippy::too_many_lines)]
mod tests;
