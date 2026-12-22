use super::{
    canonicalize_clean, is_access_denied_error, join_rel_path,
    resolve_allowed_existing_mutation_path_with_roots_for_data_dir,
    resolve_allowed_existing_path_with_roots_for_data_dir,
    resolve_allowed_existing_strict_descendant_with_roots_for_data_dir, safe_join_under_root,
    validate_local_root_with_policy, validate_log_dir_with_policy,
    validate_mount_sign_file_with_policy, LocalConfinementPolicy, MountSignFilePolicy,
    ScopedRootValidator,
};
use std::path::PathBuf;

#[test]
fn test_join_rel_path_valid_and_rejects_traversal() {
    let tmp = tempfile::TempDir::new().unwrap();
    let base = tmp.path();

    let ok = join_rel_path(base, "Anime/Season 1/poster.jpg").unwrap();
    assert_eq!(ok, base.join("Anime").join("Season 1").join("poster.jpg"));

    for bad in [
        "",
        "/",
        "../escape",
        "a/../../escape",
        "./local",
        "bad\0name",
    ] {
        assert!(
            join_rel_path(base, bad).is_err(),
            "expected join_rel_path to reject {:?}",
            bad
        );
    }
}

#[test]
fn test_scoped_root_validator_and_safe_join_under_root() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();

    let mut validator = ScopedRootValidator::new(root).unwrap();
    let path = validator.safe_join("Shows/Season 1/ep1.strm").unwrap();
    assert!(path.ends_with("ep1.strm"));

    let via_fn = safe_join_under_root(root, "Shows/Season 1/ep1.strm").unwrap();
    assert_eq!(via_fn, path);

    assert!(validator.safe_join("../escape.strm").is_err());
    assert!(safe_join_under_root(root, "a/../../escape.strm").is_err());
}

#[test]
fn test_local_confinement_policy_operator_bases() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();

    let policy = LocalConfinementPolicy::new(Some(data_dir), vec![media_dir.clone()]);
    assert!(policy.has_operator_restrictions());

    let bases = policy.resolve_operator_allowed_local_bases();
    assert_eq!(bases.len(), 1);
    assert_eq!(bases[0], canonicalize_clean(&media_dir).unwrap());
}

#[test]
fn test_root_and_policy_guards_use_normalized_path_comparisons() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("MediaRoot");
    let nested_file = media_dir.join("child.txt");
    let log_dir_existing = tmp.path().join("LogsExisting");
    let log_dir_missing = tmp.path().join("LogsMissing");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();
    std::fs::create_dir_all(&log_dir_existing).unwrap();
    std::fs::write(&nested_file, b"ok").unwrap();

    let canon_media = canonicalize_clean(&media_dir).unwrap();
    let canon_nested = canonicalize_clean(&nested_file).unwrap();
    let canon_log_existing = canonicalize_clean(&log_dir_existing).unwrap();
    let canon_tmp = canonicalize_clean(tmp.path()).unwrap();
    let expected_log_missing = canon_tmp.join("LogsMissing");

    // Prefixing with `\\?\` exercises `path_eq_or_starts_with` / `path_eq` normalization on all OSes
    // where raw `Path::starts_with` / `==` would fail or allow root-mutation bypasses.
    let verbatim_media = PathBuf::from(format!(r"\\?\{}", canon_media.display()));
    let verbatim_log_existing = PathBuf::from(format!(r"\\?\{}", canon_log_existing.display()));
    let verbatim_log_missing = PathBuf::from(format!(r"\\?\{}", expected_log_missing.display()));
    let allowed_roots = vec![verbatim_media];

    let resolved = resolve_allowed_existing_path_with_roots_for_data_dir(
        Some(&data_dir),
        &nested_file.to_string_lossy(),
        &allowed_roots,
    )
    .expect("verbatim-prefixed allowed root must still match nested existing file");
    assert_eq!(resolved, canon_nested);

    let root_err = resolve_allowed_existing_strict_descendant_with_roots_for_data_dir(
        Some(&data_dir),
        &media_dir.to_string_lossy(),
        &allowed_roots,
    )
    .expect_err("verbatim-prefixed allowed root must still block mutating the root itself");
    assert!(is_access_denied_error(&root_err.to_string()));

    let mutation_err = resolve_allowed_existing_mutation_path_with_roots_for_data_dir(
        Some(&data_dir),
        &media_dir.to_string_lossy(),
        &allowed_roots,
    )
    .expect_err("mutation resolver must reject mutating an allowed root");
    assert!(is_access_denied_error(&mutation_err.to_string()));

    let nested_mutation = resolve_allowed_existing_mutation_path_with_roots_for_data_dir(
        Some(&data_dir),
        &nested_file.to_string_lossy(),
        &allowed_roots,
    )
    .expect("strict descendant under verbatim-prefixed allowed root must be mutable");
    assert_eq!(nested_mutation.entry_path, canon_nested);

    let policy = LocalConfinementPolicy::new(Some(data_dir.clone()), vec![media_dir.clone()]);
    assert_eq!(
        validate_log_dir_with_policy(
            &policy,
            &log_dir_existing.to_string_lossy(),
            Some(&verbatim_log_existing),
        )
        .expect("existing default_log_dir must match via path_eq"),
        canon_log_existing
    );
    assert_eq!(
        validate_log_dir_with_policy(
            &policy,
            &log_dir_missing.to_string_lossy(),
            Some(&verbatim_log_missing),
        )
        .expect("non-existent default_log_dir must match via path_eq"),
        expected_log_missing
    );

    let sign_policy = MountSignFilePolicy::new(
        Some(data_dir.clone()),
        Some(data_dir),
        vec![media_dir.clone()],
    );
    assert_eq!(
        validate_mount_sign_file_with_policy(&sign_policy, &nested_file.to_string_lossy())
            .expect("existing sign file under allowlist must pass"),
        canon_nested
    );
    let missing_sign = media_dir.join("future.sign");
    assert_eq!(
        validate_mount_sign_file_with_policy(&sign_policy, &missing_sign.to_string_lossy())
            .expect("non-existent sign file under allowlist must pass"),
        canon_media.join("future.sign")
    );
    assert!(validate_local_root_with_policy(&policy, &media_dir.to_string_lossy(), true).is_ok());
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn test_mixed_case_allowed_roots_and_allowlists_match_on_case_insensitive_os() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("MediaRoot");
    let nested_file = media_dir.join("Movie.strm");
    let log_dir = tmp.path().join("DefaultLogs");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();
    std::fs::create_dir_all(&log_dir).unwrap();
    std::fs::write(&nested_file, b"ok").unwrap();

    let canon_media = canonicalize_clean(&media_dir).unwrap();
    let mixed_case_root = canon_media.parent().unwrap().join("mediaroot");
    let canon_log = canonicalize_clean(&log_dir).unwrap();
    let mixed_case_log = canon_log.parent().unwrap().join("defaultlogs");

    let allowed_roots = vec![mixed_case_root.clone()];
    assert!(resolve_allowed_existing_path_with_roots_for_data_dir(
        Some(&data_dir),
        &nested_file.to_string_lossy(),
        &allowed_roots,
    )
    .is_ok());

    let err = resolve_allowed_existing_strict_descendant_with_roots_for_data_dir(
        Some(&data_dir),
        &media_dir.to_string_lossy(),
        &allowed_roots,
    )
    .expect_err("mixed-case allowed root must not bypass root-mutation guard");
    assert!(is_access_denied_error(&err.to_string()));

    let policy = LocalConfinementPolicy::new(Some(data_dir.clone()), vec![mixed_case_root.clone()]);
    assert!(validate_local_root_with_policy(&policy, &media_dir.to_string_lossy(), true).is_ok());
    assert!(validate_log_dir_with_policy(
        &policy,
        &log_dir.to_string_lossy(),
        Some(&mixed_case_log),
    )
    .is_ok());

    let sign_policy = MountSignFilePolicy::new(
        Some(data_dir.clone()),
        Some(data_dir),
        vec![mixed_case_root],
    );
    assert!(
        validate_mount_sign_file_with_policy(&sign_policy, &nested_file.to_string_lossy()).is_ok()
    );
}

#[test]
fn test_macos_temp_dir_carve_out_and_protected_roots() {
    use super::guard::is_allowed_macos_temp_path;
    use std::path::Path;

    // Cross-platform verification of macOS temp directory carve-out helper.
    assert!(is_allowed_macos_temp_path(Path::new(
        "/var/folders/ab/cd1234/T/strmflow"
    )));
    assert!(is_allowed_macos_temp_path(Path::new(
        "/private/var/folders/ab/cd1234/T/strmflow"
    )));
    assert!(is_allowed_macos_temp_path(Path::new(
        "/Private/Var/Folders/ab/cd1234/T/strmflow"
    )));
    assert!(!is_allowed_macos_temp_path(Path::new("/var/folders2/tmp")));
    assert!(!is_allowed_macos_temp_path(Path::new("/var/root")));
    assert!(!is_allowed_macos_temp_path(Path::new("/var/db")));
    assert!(!is_allowed_macos_temp_path(Path::new("/var/run")));
    assert!(!is_allowed_macos_temp_path(Path::new("/private/var/db")));

    // On macOS, tempfile::tempdir() under /var/folders is allowed while /System, /Library,
    // and non-temp /var subtrees remain protected (case-insensitively).
    #[cfg(target_os = "macos")]
    {
        use super::{is_protected_system_path, is_protected_system_path_lexical};

        let tmp = tempfile::tempdir().expect("create macOS tempdir");
        assert!(
            !is_protected_system_path(tmp.path()),
            "macOS tempdir '{}' must not be treated as a protected system path",
            tmp.path().display()
        );
        assert!(!is_protected_system_path_lexical(tmp.path()));
        assert!(!is_protected_system_path(Path::new(
            "/var/folders/xx/yyyy/T/test"
        )));
        assert!(!is_protected_system_path(Path::new(
            "/private/var/folders/xx/yyyy/T/test"
        )));

        for blocked in [
            "/System",
            "/system",
            "/System/Library/CoreServices",
            "/Library",
            "/library",
            "/Library/Preferences",
            "/var/root",
            "/var/db",
            "/var/run",
            "/var/folders/../db",
            "/private/var/db",
        ] {
            assert!(
                is_protected_system_path(Path::new(blocked)),
                "macOS is_protected_system_path must block '{}'",
                blocked
            );
        }
        for blocked_lex in [
            "/System",
            "/system",
            "/Library",
            "/library",
            "/var/root",
            "/var/db",
            "/var/run",
            "/var/folders/../db",
        ] {
            assert!(
                is_protected_system_path_lexical(Path::new(blocked_lex)),
                "macOS is_protected_system_path_lexical must block '{}'",
                blocked_lex
            );
        }
    }
}
