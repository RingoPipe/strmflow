use clap::Parser;
use std::path::PathBuf;
use std::process::Command;
use strmflow::cli::CliArgs;
use strmflow::logging::LogFormat;

const CHILD_CASE_ENV: &str = "CLI_OVERRIDE_TEST_CASE";

const CLI_ENV_VARS: &[&str] = &[
    "STRMFLOW_LISTEN",
    "STRMFLOW_DATA_DIR",
    "STRMFLOW_LOG_LEVEL",
    "STRMFLOW_LOG_FORMAT",
    "STRMFLOW_METRICS_ENABLED",
    "STRMFLOW_METRICS_TOKEN",
    "STRMFLOW_METRICS_LOOPBACK_ONLY",
    "STRMFLOW_ALLOWED_LOCAL_ROOTS",
];

fn run_in_isolated_child(case_name: &str, env_overrides: &[(&str, &str)]) {
    // Validate all override keys before spawning so typos fail fast.
    for &(key, _) in env_overrides {
        assert!(
            CLI_ENV_VARS.contains(&key),
            "untracked CLI env var in test case {}: {}",
            case_name,
            key
        );
    }

    let exe = std::env::current_exe().expect("resolve current test executable");
    let mut cmd = Command::new(exe);
    // Remove only STRMFLOW_* keys rather than env_clear() so Windows DLL search paths stay intact.
    for &key in CLI_ENV_VARS {
        cmd.env_remove(key);
    }
    for &(key, val) in env_overrides {
        cmd.env(key, val);
    }
    cmd.env(CHILD_CASE_ENV, case_name);

    let output = cmd
        .output()
        .unwrap_or_else(|e| panic!("failed to spawn child for case {}: {}", case_name, e));
    assert!(
        output.status.success(),
        "isolated CLI env test case '{}' failed (status={:?})\nstdout:\n{}\nstderr:\n{}",
        case_name,
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn run_child_case(case_name: &str) {
    match case_name {
        "defaults_with_clean_env" => {
            let args = CliArgs::try_parse_from(["strmflow"]).expect("parse default CLI args");
            assert_eq!(args.listen, "127.0.0.1:8686");
            assert_eq!(args.data_dir, PathBuf::from("./data"));
            assert_eq!(args.log_level, None);
            assert_eq!(args.log_format, LogFormat::Text);
            assert!(!args.healthcheck);
            assert_eq!(args.metrics_enabled, None);
            assert_eq!(args.metrics_token, None);
            assert_eq!(args.metrics_loopback_only, None);
            assert!(args.allowed_local_roots.is_empty());
        }
        "env_vars_and_comma_delimited_local_roots" => {
            let args = CliArgs::try_parse_from(["strmflow"]).expect("parse CLI args from env");
            assert_eq!(args.listen, "0.0.0.0:8787");
            assert_eq!(args.data_dir, PathBuf::from("/tmp/strmflow-data"));
            assert_eq!(args.log_level.as_deref(), Some("warn"));
            assert_eq!(args.log_format, LogFormat::Json);
            assert!(!args.healthcheck);
            assert_eq!(args.metrics_enabled, Some(true));
            assert_eq!(args.metrics_token.as_deref(), Some("env-metrics-secret"));
            assert_eq!(args.metrics_loopback_only, Some(false));
            assert_eq!(
                args.allowed_local_roots,
                vec![
                    PathBuf::from("/data/one"),
                    PathBuf::from("/data/two"),
                    PathBuf::from("/data/three"),
                ]
            );
        }
        "flags_take_precedence_over_env_vars" => {
            let args = CliArgs::try_parse_from([
                "strmflow",
                "--listen",
                "127.0.0.1:9999",
                "--data-dir",
                "/cli/data",
                "--log-level",
                "info",
                "--log-format",
                "text",
                "--metrics-enabled",
                "false",
                "--metrics-token",
                "cli-token",
                "--metrics-loopback-only",
                "true",
                "--allowed-local-roots",
                "/cli/root",
            ])
            .expect("parse CLI args with flag-over-env precedence");

            assert_eq!(args.listen, "127.0.0.1:9999");
            assert_eq!(args.data_dir, PathBuf::from("/cli/data"));
            assert_eq!(args.log_level.as_deref(), Some("info"));
            assert_eq!(args.log_format, LogFormat::Text);
            assert_eq!(args.metrics_enabled, Some(false));
            assert_eq!(args.metrics_token.as_deref(), Some("cli-token"));
            assert_eq!(args.metrics_loopback_only, Some(true));
            assert_eq!(args.allowed_local_roots, vec![PathBuf::from("/cli/root")]);
        }
        "rejects_invalid_metrics_enabled_env" => {
            assert!(
                CliArgs::try_parse_from(["strmflow"]).is_err(),
                "invalid STRMFLOW_METRICS_ENABLED must be rejected"
            );
        }
        "rejects_invalid_metrics_loopback_only_env" => {
            assert!(
                CliArgs::try_parse_from(["strmflow"]).is_err(),
                "invalid STRMFLOW_METRICS_LOOPBACK_ONLY must be rejected"
            );
        }
        other => panic!("unknown CLI override test case: {}", other),
    }
}

fn main() {
    if let Ok(case_name) = std::env::var(CHILD_CASE_ENV) {
        run_child_case(&case_name);
        return;
    }

    run_in_isolated_child("defaults_with_clean_env", &[]);

    run_in_isolated_child(
        "env_vars_and_comma_delimited_local_roots",
        &[
            ("STRMFLOW_LISTEN", "0.0.0.0:8787"),
            ("STRMFLOW_DATA_DIR", "/tmp/strmflow-data"),
            ("STRMFLOW_LOG_LEVEL", "warn"),
            ("STRMFLOW_LOG_FORMAT", "json"),
            ("STRMFLOW_METRICS_ENABLED", "true"),
            ("STRMFLOW_METRICS_TOKEN", "env-metrics-secret"),
            ("STRMFLOW_METRICS_LOOPBACK_ONLY", "false"),
            (
                "STRMFLOW_ALLOWED_LOCAL_ROOTS",
                "/data/one,/data/two,/data/three",
            ),
        ],
    );

    run_in_isolated_child(
        "flags_take_precedence_over_env_vars",
        &[
            ("STRMFLOW_LISTEN", "0.0.0.0:8787"),
            ("STRMFLOW_DATA_DIR", "/env/data"),
            ("STRMFLOW_LOG_LEVEL", "error"),
            ("STRMFLOW_LOG_FORMAT", "json"),
            ("STRMFLOW_METRICS_ENABLED", "true"),
            ("STRMFLOW_METRICS_TOKEN", "env-token"),
            ("STRMFLOW_METRICS_LOOPBACK_ONLY", "false"),
            ("STRMFLOW_ALLOWED_LOCAL_ROOTS", "/env/root1,/env/root2"),
        ],
    );

    run_in_isolated_child(
        "rejects_invalid_metrics_enabled_env",
        &[("STRMFLOW_METRICS_ENABLED", "notabool")],
    );

    run_in_isolated_child(
        "rejects_invalid_metrics_loopback_only_env",
        &[("STRMFLOW_METRICS_LOOPBACK_ONLY", "2")],
    );
}
