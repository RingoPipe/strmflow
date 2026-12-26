use super::super::*;

#[test]
fn test_semver_comparison() {
    assert_eq!(parse_semver("v0.2.1"), Some((0, 2, 1)));
    assert_eq!(parse_semver("0.2.0"), Some((0, 2, 0)));
    assert_eq!(parse_semver("1.4.2-rc.1"), Some((1, 4, 2)));
    assert!(is_newer_semver("v0.2.1", "0.2.0"));
    assert!(is_newer_semver("v1.0.0", "0.9.9"));
    assert!(!is_newer_semver("v0.2.0", "0.2.0"));
    assert!(!is_newer_semver("v0.1.9", "0.2.0"));
    assert!(!is_newer_semver("dev-abc1234", "0.2.0"));
}

#[test]
fn test_docker_image_tag_parsing_and_drift_detection() {
    assert_eq!(
        split_image_repo_and_tag("ghcr.io/ringopipe/strmflow:latest"),
        ("ghcr.io/ringopipe/strmflow".into(), "latest".into())
    );
    assert_eq!(
        split_image_repo_and_tag("localhost:5000/ringopipe/strmflow:dev"),
        ("localhost:5000/ringopipe/strmflow".into(), "dev".into())
    );
    assert_eq!(
        split_image_repo_and_tag("ringopipe/strmflow:0.2.0@sha256:deadbeef"),
        ("ringopipe/strmflow".into(), "0.2.0".into())
    );

    assert_eq!(
        infer_channel_from_image_tag("ghcr.io/ringopipe/strmflow:latest").as_deref(),
        Some("stable")
    );
    assert_eq!(
        infer_channel_from_image_tag("ghcr.io/ringopipe/strmflow:dev").as_deref(),
        Some("dev")
    );
    assert_eq!(
        infer_channel_from_image_tag("ghcr.io/ringopipe/strmflow:dev-7d82be8").as_deref(),
        Some("dev")
    );

    assert!(
        compose_drift_warning_for_channel("ghcr.io/ringopipe/strmflow:latest", "stable").is_none()
    );
    assert!(compose_drift_warning_for_channel("ghcr.io/ringopipe/strmflow:dev", "dev").is_none());
    assert!(
        compose_drift_warning_for_channel("ghcr.io/ringopipe/strmflow:latest", "dev").is_some()
    );
    assert!(
        compose_drift_warning_for_channel("ghcr.io/ringopipe/strmflow:dev", "stable").is_some()
    );

    assert!(pinned_tag_warning_for_image("ghcr.io/ringopipe/strmflow:0.2.0", "stable").is_some());
    assert!(pinned_tag_warning_for_image("ghcr.io/ringopipe/strmflow:latest", "stable").is_none());
    assert!(pinned_tag_warning_for_image("ghcr.io/ringopipe/strmflow:dev", "dev").is_none());
}

#[test]
fn test_sha256_sums_verification() {
    let data = b"strmflow-release-binary-bytes";
    let mut hasher = sha2::Sha256::new();
    use sha2::Digest;
    hasher.update(data);
    let hex = format!("{:x}", hasher.finalize());
    let sums = format!("{}  strmflow-v0.2.1-x86_64-unknown-linux-gnu.tar.gz\n", hex);

    binary::verify_sha256_sums(
        &sums,
        "strmflow-v0.2.1-x86_64-unknown-linux-gnu.tar.gz",
        data,
    )
    .expect("valid sha256 should pass");
    assert!(binary::verify_sha256_sums(
        &sums,
        "strmflow-v0.2.1-x86_64-unknown-linux-gnu.tar.gz",
        b"tampered"
    )
    .is_err());
    assert!(binary::verify_sha256_sums(&sums, "missing.tar.gz", data).is_err());
}

#[test]
fn test_release_asset_spec_for_all_five_platforms_and_unsupported() {
    let cases: &[(&str, &str, &[&str], &str)] = &[
        (
            "linux",
            "x86_64",
            &["-linux-amd64.tar.gz", "-x86_64-unknown-linux-gnu.tar.gz"],
            "strmflow",
        ),
        (
            "linux",
            "aarch64",
            &["-linux-arm64.tar.gz", "-aarch64-unknown-linux-gnu.tar.gz"],
            "strmflow",
        ),
        (
            "windows",
            "x86_64",
            &["-windows-amd64.zip", "-x86_64-pc-windows-msvc.zip"],
            "strmflow.exe",
        ),
        (
            "macos",
            "aarch64",
            &["-macos-arm64.tar.gz", "-aarch64-apple-darwin.tar.gz"],
            "strmflow",
        ),
        (
            "macos",
            "x86_64",
            &["-macos-amd64.tar.gz", "-x86_64-apple-darwin.tar.gz"],
            "strmflow",
        ),
    ];

    for &(os, arch, expected_suffixes, expected_bin) in cases {
        let (suffixes, bin_name) = binary::release_asset_spec_for(os, arch)
            .unwrap_or_else(|| panic!("expected asset spec for ({os}, {arch})"));
        assert_eq!(suffixes, expected_suffixes);
        assert_eq!(bin_name, expected_bin);
        assert!(
            !suffixes[0].contains("unknown"),
            "preferred suffix for ({os}, {arch}) must not contain raw unknown triple"
        );
    }

    assert_eq!(
        binary::current_release_asset_spec(),
        binary::release_asset_spec_for(std::env::consts::OS, std::env::consts::ARCH)
    );

    for &(os, arch) in &[
        ("windows", "aarch64"),
        ("freebsd", "x86_64"),
        ("linux", "riscv64"),
        ("macos", "arm"),
    ] {
        assert_eq!(binary::release_asset_spec_for(os, arch), None);
    }
}

#[test]
fn test_release_asset_spec_prefers_clean_suffix_over_legacy_fallback() {
    let pick_best = |os: &str, arch: &str, names: &[&str]| -> Option<String> {
        let (suffixes, _) = binary::release_asset_spec_for(os, arch)?;
        let mut best_rank: Option<usize> = None;
        let mut best_name: Option<String> = None;
        for &name in names {
            if let Some(rank) = suffixes.iter().position(|suffix| name.ends_with(suffix)) {
                if best_rank.is_none_or(|best| rank < best) {
                    best_rank = Some(rank);
                    best_name = Some(name.to_string());
                }
            }
        }
        best_name
    };

    // Preferred clean archive name must win even when legacy target triple appears earlier.
    assert_eq!(
        pick_best(
            "linux",
            "x86_64",
            &[
                "strmflow-v0.3.3-x86_64-unknown-linux-gnu.tar.gz",
                "strmflow-v0.3.3-linux-amd64.tar.gz",
            ],
        )
        .as_deref(),
        Some("strmflow-v0.3.3-linux-amd64.tar.gz")
    );
    assert_eq!(
        pick_best(
            "windows",
            "x86_64",
            &[
                "strmflow-v0.3.3-x86_64-pc-windows-msvc.zip",
                "strmflow-v0.3.3-windows-amd64.zip",
            ],
        )
        .as_deref(),
        Some("strmflow-v0.3.3-windows-amd64.zip")
    );
    assert_eq!(
        pick_best(
            "macos",
            "aarch64",
            &[
                "strmflow-v0.3.3-aarch64-apple-darwin.tar.gz",
                "strmflow-v0.3.3-macos-arm64.tar.gz",
            ],
        )
        .as_deref(),
        Some("strmflow-v0.3.3-macos-arm64.tar.gz")
    );

    // Legacy archive name remains selectable when clean name is absent.
    assert_eq!(
        pick_best(
            "macos",
            "x86_64",
            &["strmflow-v0.3.3-x86_64-apple-darwin.tar.gz"],
        )
        .as_deref(),
        Some("strmflow-v0.3.3-x86_64-apple-darwin.tar.gz")
    );
}

#[test]
fn test_sha256_sums_strips_leading_dot_slash_and_binary_marker() {
    use sha2::Digest;

    let data = b"strmflow-atomic-checksum-test-payload";
    let mut hasher = sha2::Sha256::new();
    hasher.update(data);
    let hex = format!("{:x}", hasher.finalize());

    let filename = "strmflow-v0.3.4-macos-arm64.tar.gz";
    let dot_slash_sums = format!("{hex}  ./{filename}\n");
    binary::verify_sha256_sums(&dot_slash_sums, filename, data)
        .expect("leading ./ prefix in SHA256SUMS.txt should be stripped");

    let binary_dot_slash_sums = format!("{hex} *./{filename}\n");
    binary::verify_sha256_sums(&binary_dot_slash_sums, filename, data)
        .expect("leading *./ prefix in SHA256SUMS.txt should be stripped");

    let star_sums = format!("{hex} *{filename}\n");
    binary::verify_sha256_sums(&star_sums, filename, data)
        .expect("leading * prefix in SHA256SUMS.txt should be stripped");

    assert!(
        binary::verify_sha256_sums(&dot_slash_sums, filename, b"corrupted").is_err(),
        "corrupted payload must still fail verification"
    );
}

#[test]
fn test_semver_and_channel_edge_cases() {
    assert_eq!(parse_semver("V2.3"), Some((2, 3, 0)));
    assert_eq!(parse_semver("  v1.2.3+build.99  "), Some((1, 2, 3)));
    assert_eq!(parse_semver("0.0.0-alpha.1+meta"), Some((0, 0, 0)));
    assert_eq!(parse_semver(""), None);
    assert_eq!(parse_semver("v"), None);
    assert_eq!(parse_semver("1"), None);
    assert_eq!(parse_semver("1.two.3"), None);
    assert_eq!(parse_semver("9999999999999999999999999.0.0"), None);

    assert!(is_newer_semver("0.3.1", "0.3.0"));
    assert!(is_newer_semver("0.4.0", "0.3.9"));
    assert!(!is_newer_semver("0.3.0-rc.2", "0.3.0-rc.1"));
    assert!(!is_newer_semver("0.3.1", "not-a-semver"));

    assert_eq!(
        split_image_repo_and_tag("strmflow"),
        ("strmflow".into(), "latest".into())
    );
    assert_eq!(
        split_image_repo_and_tag("localhost:5000/ringopipe/strmflow"),
        ("localhost:5000/ringopipe/strmflow".into(), "latest".into())
    );
    assert_eq!(
        split_image_repo_and_tag("ghcr.io/ringopipe/strmflow@sha256:abcdef"),
        ("ghcr.io/ringopipe/strmflow".into(), "latest".into())
    );
    assert_eq!(
        split_image_repo_and_tag("   "),
        (String::new(), "latest".into())
    );

    assert_eq!(infer_channel_from_image_tag("   "), None);
    assert_eq!(
        infer_channel_from_image_tag("ghcr.io/ringopipe/strmflow:DEV").as_deref(),
        Some("dev")
    );
    assert_eq!(
        infer_channel_from_image_tag("ghcr.io/ringopipe/strmflow:DEV-1234abcd").as_deref(),
        Some("dev")
    );
    assert_eq!(
        infer_channel_from_image_tag("ghcr.io/ringopipe/strmflow:v0.3.3").as_deref(),
        Some("stable")
    );

    assert_eq!(resolve_effective_channel(" STABLE ", "dev"), "stable");
    assert_eq!(resolve_effective_channel("dev", "stable"), "dev");
    assert_eq!(resolve_effective_channel("auto", "dev"), "dev");
    assert_eq!(resolve_effective_channel("", "stable"), "stable");
    assert_eq!(resolve_effective_channel("unknown", "custom"), "stable");

    assert_eq!(
        build_target_image_for_channel("", "dev"),
        "ghcr.io/ringopipe/strmflow:dev"
    );
    assert_eq!(
        build_target_image_for_channel("   ", "stable"),
        "ghcr.io/ringopipe/strmflow:latest"
    );
    assert_eq!(
        build_target_image_for_channel("localhost:5000/org/strmflow:v0.3.2", "dev"),
        "localhost:5000/org/strmflow:dev"
    );
    assert_eq!(
        build_target_image_for_channel("localhost:5000/org/strmflow:dev-abc", "stable"),
        "localhost:5000/org/strmflow:latest"
    );

    assert!(!is_pinned_version_tag(""));
    assert!(!is_pinned_version_tag("latest"));
    assert!(!is_pinned_version_tag("DEV"));
    assert!(!is_pinned_version_tag("nightly"));
    assert!(is_pinned_version_tag("DEV-abc1234"));
    assert!(is_pinned_version_tag("v0.3.3"));
    assert!(is_pinned_version_tag("2026.01"));

    assert!(compose_drift_warning_for_channel("   ", "stable").is_none());
    let dev_pin_warn =
        pinned_tag_warning_for_image("ghcr.io/ringopipe/strmflow:dev-abc1234", "dev")
            .expect("dev-sha tag must trigger pinned warning");
    assert!(dev_pin_warn.contains(":dev-abc1234"));
    assert!(dev_pin_warn.contains(":dev"));
}

#[test]
fn test_sha256_sums_case_insensitivity_and_malformed_lines() {
    use sha2::Digest;

    let data = b"deterministic-checksum-payload";
    let mut hasher = sha2::Sha256::new();
    hasher.update(data);
    let lower_hex = format!("{:x}", hasher.finalize());
    let upper_hex = lower_hex.to_ascii_uppercase();
    let filename = "strmflow-v0.3.3-linux-amd64.tar.gz";

    let sums_with_noise = format!(
        "\n# comment line\nshort_hash {filename}\n{non_hex}  {filename}\n{upper_hex}  {filename}\n",
        non_hex = "g".repeat(64),
    );
    binary::verify_sha256_sums(&sums_with_noise, filename, data)
        .expect("valid uppercase hash after malformed lines should pass");
    binary::verify_sha256_hex(&sums_with_noise, filename, &format!("  {} \n", upper_hex))
        .expect("actual_hex should be trimmed and case-insensitive");

    let only_malformed = format!(
        "{short}  {filename}\n{non_hex}  {filename}\nonly_one_column\n",
        short = "a".repeat(63),
        non_hex = "z".repeat(64),
    );
    let err = binary::verify_sha256_sums(&only_malformed, filename, data)
        .expect_err("malformed checksum lines must not match");
    assert!(err.to_string().contains("未找到"));
}
