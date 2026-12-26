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

fn run_isolated_case(test_name: &str, env_overrides: &[(&str, &str)], body: impl FnOnce()) {
    if std::env::var(CHILD_CASE_ENV).ok().as_deref() == Some(test_name) {
        body();
        return;
    }

    // Validate all override keys before spawning so typos fail fast.
    for &(key, _) in env_overrides {
        assert!(
            CLI_ENV_VARS.contains(&key),
            "untracked CLI env var in test case {}: {}",
            test_name,
            key
        );
    }

    let exe = std::env::current_exe().expect("resolve current test executable");
    let mut cmd = Command::new(exe);
    cmd.arg("--exact")
        .arg(test_name)
        .arg("--test-threads=1")
        .arg("--nocapture");
    // Remove only STRMFLOW_* keys rather than env_clear() so Windows DLL search paths stay intact.
    for &key in CLI_ENV_VARS {
        cmd.env_remove(key);
    }
    for &(key, val) in env_overrides {
        cmd.env(key, val);
    }
    cmd.env(CHILD_CASE_ENV, test_name);

    let output = cmd
        .output()
        .unwrap_or_else(|e| panic!("failed to spawn child for case {}: {}", test_name, e));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "isolated CLI env test case '{}' failed (status={:?})\nstdout:\n{}\nstderr:\n{}",
        test_name,
        output.status,
        stdout,
        stderr
    );
}

#[test]
fn defaults_with_clean_env() {
    run_isolated_case("defaults_with_clean_env", &[], || {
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
    });
}

#[test]
fn env_vars_and_comma_delimited_local_roots() {
    run_isolated_case(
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
        || {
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
        },
    );
}

#[test]
fn flags_take_precedence_over_env_vars() {
    run_isolated_case(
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
        || {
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
        },
    );
}

#[test]
fn rejects_invalid_metrics_enabled_env() {
    run_isolated_case(
        "rejects_invalid_metrics_enabled_env",
        &[("STRMFLOW_METRICS_ENABLED", "notabool")],
        || {
            assert!(
                CliArgs::try_parse_from(["strmflow"]).is_err(),
                "invalid STRMFLOW_METRICS_ENABLED must be rejected"
            );
        },
    );
}

#[test]
fn rejects_invalid_metrics_loopback_only_env() {
    run_isolated_case(
        "rejects_invalid_metrics_loopback_only_env",
        &[("STRMFLOW_METRICS_LOOPBACK_ONLY", "2")],
        || {
            assert!(
                CliArgs::try_parse_from(["strmflow"]).is_err(),
                "invalid STRMFLOW_METRICS_LOOPBACK_ONLY must be rejected"
            );
        },
    );
}

#[test]
fn validate_handles_env_override_boundaries() {
    run_isolated_case(
        "validate_handles_env_override_boundaries",
        &[
            ("STRMFLOW_LISTEN", "127.0.0.1:8686"),
            ("STRMFLOW_DATA_DIR", "/tmp/strmflow-valid"),
            ("STRMFLOW_ALLOWED_LOCAL_ROOTS", "/srv/media,/mnt/nas"),
        ],
        || {
            let args = CliArgs::try_parse_from(["strmflow"]).expect("valid env overrides parse");
            assert!(args.validate().is_ok());
        },
    );
}

#[test]
fn rejects_empty_allowed_local_roots_env() {
    run_isolated_case(
        "rejects_empty_allowed_local_roots_env",
        &[("STRMFLOW_ALLOWED_LOCAL_ROOTS", "")],
        || {
            assert!(
                CliArgs::try_parse_from(["strmflow"]).is_err(),
                "empty STRMFLOW_ALLOWED_LOCAL_ROOTS must be rejected"
            );
        },
    );
}

#[test]
fn validate_rejects_invalid_listen_and_empty_data_dir_env() {
    run_isolated_case(
        "validate_rejects_invalid_listen_and_empty_data_dir_env",
        &[
            ("STRMFLOW_LISTEN", "not-a-socket"),
            ("STRMFLOW_DATA_DIR", "   "),
        ],
        || {
            let args = CliArgs::try_parse_from(["strmflow"]).expect("raw env strings parse");
            assert!(args.validate().is_err());
        },
    );
}
