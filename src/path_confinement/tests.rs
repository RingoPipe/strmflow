use super::{
    canonicalize_clean, check_symlink_confined_for_data_dir, is_access_denied_error,
    is_path_within_allowed_roots_for_data_dir, join_rel_path,
    resolve_allowed_existing_mutation_path_with_roots_for_data_dir,
    resolve_allowed_existing_path_with_roots_for_data_dir,
    resolve_allowed_existing_strict_descendant_with_roots_for_data_dir,
    resolve_allowed_target_path_with_roots_for_data_dir, safe_join_under_root,
    validate_local_root_with_policy, validate_log_dir_with_policy,
    validate_mount_sign_file_with_policy, LocalConfinementContext, LocalConfinementPolicy,
    MountSignFilePolicy, ScopedRootValidator,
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

#[test]
fn test_scoped_root_validator_guards_caching_and_strm_modes() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    let nested_data = media_dir.join("embedded_data");
    let existing_dir = media_dir.join("Shows").join("Season 1");
    let file_as_parent = media_dir.join("not_a_dir");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&nested_data).unwrap();
    std::fs::create_dir_all(&existing_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    std::fs::write(&file_as_parent, b"plain").unwrap();

    let canon_media = canonicalize_clean(&media_dir).unwrap();

    // Validator rejects protected system root, data_dir root, and root outside allowed_roots.
    let protected_err = ScopedRootValidator::with_guards(
        PathBuf::from("/etc").as_path(),
        Some(vec![canon_media.clone()]),
        None,
    )
    .expect_err("protected system path must be rejected");
    assert!(is_access_denied_error(&protected_err.to_string()));

    let data_root_err = ScopedRootValidator::with_guards(
        &data_dir,
        Some(vec![canonicalize_clean(tmp.path()).unwrap()]),
        Some(data_dir.clone()),
    )
    .expect_err("data_dir must be rejected as validator base");
    assert!(is_access_denied_error(&data_root_err.to_string()));

    let outside_err = ScopedRootValidator::with_guards(
        &outside_dir,
        Some(vec![canon_media.clone()]),
        Some(data_dir.clone()),
    )
    .expect_err("base outside allowed_roots must be rejected");
    assert!(is_access_denied_error(&outside_err.to_string()));

    // Validator with guards caches verified existing parent dirs and blocks nested data_dir.
    let mut validator = ScopedRootValidator::with_guards(
        &media_dir,
        Some(vec![canon_media.clone()]),
        Some(nested_data),
    )
    .unwrap();
    assert_eq!(validator.base(), media_dir.as_path());
    assert_eq!(validator.resolved_base(), canon_media.as_path());
    assert_eq!(validator.verified_dir_count(), 0);

    let joined = validator.safe_join("Shows//Season 1///ep1.mkv").unwrap();
    assert_eq!(joined, existing_dir.join("ep1.mkv"));
    assert_eq!(validator.verified_dir_count(), 2);

    // Repeating under the same verified parent reuses cache without growing it.
    let strm = validator
        .target_strm_path("Shows/Season 1/ep1.1080p.mkv")
        .unwrap();
    assert_eq!(strm, existing_dir.join("ep1.1080p.strm"));
    assert_eq!(validator.verified_dir_count(), 2);

    let no_ext_strm = validator.target_strm_path("Shows/Season 1/ep2").unwrap();
    assert_eq!(no_ext_strm, existing_dir.join("ep2.strm"));

    // Backslash separators and Windows sanitization mode.
    let win_joined = validator
        .safe_join_with_mode(r"Shows\Season 1\ep:3?.mkv", true)
        .unwrap();
    assert!(win_joined.starts_with(&existing_dir));
    assert!(!win_joined
        .file_name()
        .unwrap()
        .to_string_lossy()
        .contains(':'));

    let win_strm = validator
        .target_strm_path_with_mode(r"Shows\Season 1\ep:3?.mkv", true)
        .unwrap();
    assert_eq!(win_strm.extension().and_then(|e| e.to_str()), Some("strm"));

    // Invalid inputs rejected in both normal and Windows sanitization modes.
    for bad in [
        "", "///", r"\\\", "/abs", r"\abs", ".", "..", "a/../b", "a/./b", "bad\0seg",
    ] {
        assert!(
            validator.safe_join_with_mode(bad, false).is_err(),
            "expected safe_join(false) to reject {:?}",
            bad
        );
        assert!(
            validator.safe_join_with_mode(bad, true).is_err(),
            "expected safe_join(true) to reject {:?}",
            bad
        );
    }

    // Candidate entering nested data_dir must be rejected.
    let data_entry_err = validator
        .safe_join("embedded_data/db.sqlite")
        .expect_err("candidate entering data_dir must be rejected");
    assert!(is_access_denied_error(&data_entry_err.to_string()));

    // Regular file used as parent directory is rejected when allowed_roots is configured.
    let file_parent_err = validator
        .safe_join("not_a_dir/child.strm")
        .expect_err("regular file parent must be rejected when allowed_roots is set");
    assert!(file_parent_err.to_string().contains("不是目录"));
}

#[cfg(unix)]
#[test]
fn test_scoped_root_validator_symlink_security_boundaries() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("root");
    let data_dir = tmp.path().join("data");
    let outside = tmp.path().join("outside");
    let inner_dir = base.join("inner");
    let inner_file = inner_dir.join("movie.strm");
    let outside_file = outside.join("secret.txt");
    std::fs::create_dir_all(&inner_dir).unwrap();
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(&inner_file, b"ok").unwrap();
    std::fs::write(&outside_file, b"secret").unwrap();

    symlink(&inner_dir, base.join("link_inner_dir")).unwrap();
    symlink(&inner_file, base.join("link_inner_file.strm")).unwrap();
    symlink(&outside, base.join("link_escape_dir")).unwrap();
    symlink(&outside_file, base.join("link_escape_file.strm")).unwrap();
    symlink(&base, base.join("link_self_root")).unwrap();
    symlink(&data_dir, base.join("link_data_dir")).unwrap();
    symlink(&inner_file, base.join("link_to_file")).unwrap();
    symlink(base.join("missing_target"), base.join("link_dangling")).unwrap();

    let canon_base = canonicalize_clean(&base).unwrap();
    let mut validator =
        ScopedRootValidator::with_guards(&base, Some(vec![canon_base]), Some(data_dir)).unwrap();

    // Confined symlinks inside base are allowed.
    assert!(validator.safe_join("link_inner_dir/movie.strm").is_ok());
    assert!(validator.safe_join("link_inner_dir/future.strm").is_ok());
    assert!(validator.safe_join("link_inner_file.strm").is_ok());

    // Escaping, self-root, data_dir, dangling, and file-as-parent symlinks are rejected.
    for blocked in [
        "link_escape_dir/secret.txt",
        "link_escape_dir/new_file.strm",
        "link_escape_file.strm",
        "link_self_root",
        "link_data_dir/db.sqlite",
        "link_dangling",
        "link_dangling/child.strm",
        "link_to_file/child.strm",
    ] {
        assert!(
            validator.safe_join(blocked).is_err(),
            "expected symlink path {:?} to be rejected",
            blocked
        );
    }
}

#[test]
fn test_local_confinement_context_and_roots_resolvers_edge_cases() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allowed = tmp.path().join("allowed");
    let outside = tmp.path().join("outside");
    let existing_file = allowed.join("video.mkv");
    let outside_file = outside.join("secret.mkv");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allowed).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(&existing_file, b"ok").unwrap();
    std::fs::write(&outside_file, b"no").unwrap();

    let canon_allowed = canonicalize_clean(&allowed).unwrap();
    let canon_existing = canonicalize_clean(&existing_file).unwrap();
    let canon_outside = canonicalize_clean(&outside_file).unwrap();
    let canon_data = canonicalize_clean(&data_dir).unwrap();
    let allowed_roots = vec![canon_allowed.clone()];

    let ctx = LocalConfinementContext::new(Some(&data_dir), allowed_roots.clone());
    assert!(ctx.is_canonical_path_allowed(&canon_existing));
    assert!(!ctx.is_canonical_path_allowed(&canon_outside));
    assert!(!ctx.is_canonical_path_allowed(&canon_data));
    assert!(!ctx.is_canonical_path_allowed(PathBuf::from("/etc/passwd").as_path()));

    assert!(is_path_within_allowed_roots_for_data_dir(
        Some(&data_dir),
        &canon_existing,
        &allowed_roots
    ));
    assert!(!is_path_within_allowed_roots_for_data_dir(
        Some(&data_dir),
        &canon_data,
        &allowed_roots
    ));
    assert!(
        !check_symlink_confined_for_data_dir(Some(&data_dir), &existing_file, &allowed_roots)
            .unwrap()
    );

    // Empty and NUL inputs are rejected across all root resolvers.
    for bad in ["", "   ", "bad\0path"] {
        assert!(is_access_denied_error(
            &resolve_allowed_existing_path_with_roots_for_data_dir(
                Some(&data_dir),
                bad,
                &allowed_roots
            )
            .unwrap_err()
            .to_string()
        ));
        assert!(is_access_denied_error(
            &resolve_allowed_target_path_with_roots_for_data_dir(
                Some(&data_dir),
                bad,
                &allowed_roots
            )
            .unwrap_err()
            .to_string()
        ));
        assert!(is_access_denied_error(
            &resolve_allowed_existing_mutation_path_with_roots_for_data_dir(
                Some(&data_dir),
                bad,
                &allowed_roots
            )
            .unwrap_err()
            .to_string()
        ));
    }

    // Non-existent path outside allowed roots yields access-denied (not NotFound).
    let outside_missing = outside.join("nope.mkv");
    let out_missing_err = resolve_allowed_existing_path_with_roots_for_data_dir(
        Some(&data_dir),
        &outside_missing.to_string_lossy(),
        &allowed_roots,
    )
    .unwrap_err();
    assert!(is_access_denied_error(&out_missing_err.to_string()));

    // Non-existent path inside allowed roots yields NotFound (not access-denied).
    let inside_missing = allowed.join("missing.mkv");
    let in_missing_err = resolve_allowed_existing_path_with_roots_for_data_dir(
        Some(&data_dir),
        &inside_missing.to_string_lossy(),
        &allowed_roots,
    )
    .unwrap_err();
    assert!(!is_access_denied_error(&in_missing_err.to_string()));
    assert!(in_missing_err.to_string().contains("不存在"));

    // Existing path in data_dir, outside allowed roots, or protected path yields access-denied.
    for denied in [
        data_dir.to_string_lossy().to_string(),
        outside_file.to_string_lossy().to_string(),
        "/etc".to_string(),
    ] {
        let err = resolve_allowed_existing_path_with_roots_for_data_dir(
            Some(&data_dir),
            &denied,
            &allowed_roots,
        )
        .unwrap_err();
        assert!(is_access_denied_error(&err.to_string()));
    }

    // Target path resolver: valid non-existent target, file-as-ancestor, and data_dir ancestor.
    let target_ok = resolve_allowed_target_path_with_roots_for_data_dir(
        Some(&data_dir),
        &allowed.join("sub/new.strm").to_string_lossy(),
        &allowed_roots,
    )
    .unwrap();
    assert_eq!(target_ok, canon_allowed.join("sub/new.strm"));

    let file_ancestor_err = resolve_allowed_target_path_with_roots_for_data_dir(
        Some(&data_dir),
        &existing_file.join("child.strm").to_string_lossy(),
        &allowed_roots,
    )
    .unwrap_err();
    assert!(file_ancestor_err.to_string().contains("不是目录"));

    let data_target_err = resolve_allowed_target_path_with_roots_for_data_dir(
        Some(&data_dir),
        &data_dir.join("new.db").to_string_lossy(),
        &allowed_roots,
    )
    .unwrap_err();
    assert!(is_access_denied_error(&data_target_err.to_string()));

    // Strict descendant rejects ancestor of data_dir even if allowed_roots permits parent.
    let parent_allowed = vec![canonicalize_clean(tmp.path()).unwrap()];
    let ancestor_err = resolve_allowed_existing_strict_descendant_with_roots_for_data_dir(
        Some(&data_dir),
        &tmp.path().to_string_lossy(),
        &parent_allowed,
    )
    .unwrap_err();
    assert!(is_access_denied_error(&ancestor_err.to_string()));
}

#[cfg(unix)]
#[test]
fn test_roots_symlink_confinement_and_mutation_path_handling() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allowed = tmp.path().join("allowed");
    let outside = tmp.path().join("outside");
    let inner_file = allowed.join("real.mkv");
    let outside_file = outside.join("secret.mkv");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allowed).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(&inner_file, b"ok").unwrap();
    std::fs::write(&outside_file, b"secret").unwrap();

    let confined_link = allowed.join("confined_link.mkv");
    let escaping_link = allowed.join("escaping_link.mkv");
    let dangling_link = allowed.join("dangling_link.mkv");
    symlink(&inner_file, &confined_link).unwrap();
    symlink(&outside_file, &escaping_link).unwrap();
    symlink(allowed.join("missing.mkv"), &dangling_link).unwrap();

    let canon_allowed = canonicalize_clean(&allowed).unwrap();
    let canon_inner = canonicalize_clean(&inner_file).unwrap();
    let allowed_roots = vec![canon_allowed.clone()];
    let ctx = LocalConfinementContext::new(Some(&data_dir), allowed_roots.clone());

    assert_eq!(
        ctx.check_symlink_target(&confined_link).unwrap(),
        canon_inner
    );
    assert!(is_access_denied_error(
        &ctx.check_symlink_target(&escaping_link)
            .unwrap_err()
            .to_string()
    ));
    assert!(is_access_denied_error(
        &ctx.check_symlink_target(&dangling_link)
            .unwrap_err()
            .to_string()
    ));

    assert!(
        check_symlink_confined_for_data_dir(Some(&data_dir), &confined_link, &allowed_roots)
            .unwrap()
    );
    assert!(is_access_denied_error(
        &check_symlink_confined_for_data_dir(Some(&data_dir), &escaping_link, &allowed_roots)
            .unwrap_err()
            .to_string()
    ));
    assert!(is_access_denied_error(
        &check_symlink_confined_for_data_dir(Some(&data_dir), &dangling_link, &allowed_roots)
            .unwrap_err()
            .to_string()
    ));

    // Mutation resolver preserves non-dereferenced symlink entry_path and canonical target_path.
    let resolved_mut = resolve_allowed_existing_mutation_path_with_roots_for_data_dir(
        Some(&data_dir),
        &confined_link.to_string_lossy(),
        &allowed_roots,
    )
    .unwrap();
    assert!(resolved_mut.is_symlink);
    assert_eq!(
        resolved_mut.entry_path,
        canon_allowed.join("confined_link.mkv")
    );
    assert_eq!(resolved_mut.target_path, canon_inner);

    // Escaping and dangling symlinks are rejected by existing, target, and mutation resolvers.
    for link in [&escaping_link, &dangling_link] {
        let s = link.to_string_lossy();
        assert!(is_access_denied_error(
            &resolve_allowed_existing_path_with_roots_for_data_dir(
                Some(&data_dir),
                &s,
                &allowed_roots
            )
            .unwrap_err()
            .to_string()
        ));
        assert!(is_access_denied_error(
            &resolve_allowed_target_path_with_roots_for_data_dir(
                Some(&data_dir),
                &s,
                &allowed_roots
            )
            .unwrap_err()
            .to_string()
        ));
        assert!(is_access_denied_error(
            &resolve_allowed_existing_mutation_path_with_roots_for_data_dir(
                Some(&data_dir),
                &s,
                &allowed_roots
            )
            .unwrap_err()
            .to_string()
        ));
    }
}

#[test]
fn test_scoped_root_nonexistent_base_file_parent_without_roots_and_sibling_prefix_collision() {
    let tmp = tempfile::tempdir().unwrap();
    let future_base = tmp.path().join("not_yet_created").join("media");
    let mut validator = ScopedRootValidator::new(&future_base).unwrap();
    let joined = validator.safe_join("Movies/film.strm").unwrap();
    assert_eq!(joined, future_base.join("Movies").join("film.strm"));
    assert_eq!(validator.verified_dir_count(), 0);

    // Without allowed_roots, a regular file used as parent does not bail in safe_join.
    let existing_base = tmp.path().join("existing_base");
    std::fs::create_dir_all(&existing_base).unwrap();
    std::fs::write(existing_base.join("file_parent"), b"x").unwrap();
    let mut unguarded = ScopedRootValidator::new(&existing_base).unwrap();
    assert!(unguarded.safe_join("file_parent/child.strm").is_ok());

    // Sibling prefix collision (/allowed vs /allowed2) must be rejected across root resolvers.
    let data_dir = tmp.path().join("data");
    let allowed = tmp.path().join("allowed");
    let allowed2 = tmp.path().join("allowed2");
    let sibling_file = allowed2.join("video.mkv");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allowed).unwrap();
    std::fs::create_dir_all(&allowed2).unwrap();
    std::fs::write(&sibling_file, b"ok").unwrap();

    let allowed_roots = vec![canonicalize_clean(&allowed).unwrap()];
    let sibling_str = sibling_file.to_string_lossy();
    assert!(is_access_denied_error(
        &resolve_allowed_existing_path_with_roots_for_data_dir(
            Some(&data_dir),
            &sibling_str,
            &allowed_roots,
        )
        .unwrap_err()
        .to_string()
    ));
    assert!(is_access_denied_error(
        &resolve_allowed_target_path_with_roots_for_data_dir(
            Some(&data_dir),
            &allowed2.join("new.strm").to_string_lossy(),
            &allowed_roots,
        )
        .unwrap_err()
        .to_string()
    ));
    assert!(is_access_denied_error(
        &resolve_allowed_existing_mutation_path_with_roots_for_data_dir(
            Some(&data_dir),
            &sibling_str,
            &allowed_roots,
        )
        .unwrap_err()
        .to_string()
    ));
}

#[cfg(unix)]
#[test]
fn test_symlink_chains_traversed_symlink_no_cache_and_trailing_slash_mutation() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let base = tmp.path().join("root");
    let outside = tmp.path().join("outside");
    let real_sub = base.join("real").join("nested");
    let real_file = real_sub.join("ep.strm");
    let outside_file = outside.join("secret.strm");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&real_sub).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(&real_file, b"ok").unwrap();
    std::fs::write(&outside_file, b"secret").unwrap();

    // Multi-hop symlink chain staying inside root vs escaping outside root.
    symlink(base.join("real"), base.join("hop1_in")).unwrap();
    symlink(base.join("hop1_in"), base.join("hop2_in")).unwrap();
    symlink(&outside, base.join("hop1_out")).unwrap();
    symlink(base.join("hop1_out"), base.join("hop2_out")).unwrap();

    let canon_base = canonicalize_clean(&base).unwrap();
    let mut validator = ScopedRootValidator::with_guards(
        &base,
        Some(vec![canon_base.clone()]),
        Some(data_dir.clone()),
    )
    .unwrap();

    // Traversing symlink -> real subdir -> existing file succeeds and does not cache traversed dirs.
    assert!(validator.safe_join("hop2_in/nested/ep.strm").is_ok());
    assert_eq!(
        validator.verified_dir_count(),
        0,
        "directories traversed through symlinks must not be cached in verified_dirs"
    );
    assert!(validator.safe_join("hop2_out/secret.strm").is_err());

    // Trailing slash on a confined directory symlink must still resolve with is_symlink == true.
    let allowed_roots = vec![canon_base.clone()];
    let trailing = format!("{}/", base.join("hop1_in").display());
    let mut_res = resolve_allowed_existing_mutation_path_with_roots_for_data_dir(
        Some(&data_dir),
        &trailing,
        &allowed_roots,
    )
    .unwrap();
    assert!(mut_res.is_symlink);
    assert_eq!(mut_res.entry_path, canon_base.join("hop1_in"));
    assert_eq!(
        mut_res.target_path,
        canonicalize_clean(&base.join("real")).unwrap()
    );

    // Non-existent path in mutation resolver: inside allowed root -> NotFound, outside -> denied.
    let in_missing = resolve_allowed_existing_mutation_path_with_roots_for_data_dir(
        Some(&data_dir),
        &base.join("does_not_exist.strm").to_string_lossy(),
        &allowed_roots,
    )
    .unwrap_err();
    assert!(!is_access_denied_error(&in_missing.to_string()));

    let out_missing = resolve_allowed_existing_mutation_path_with_roots_for_data_dir(
        Some(&data_dir),
        &outside.join("does_not_exist.strm").to_string_lossy(),
        &allowed_roots,
    )
    .unwrap_err();
    assert!(is_access_denied_error(&out_missing.to_string()));

    // Trailing slash and trailing '/.' on a symlink escaping allowed_roots must still be blocked
    // by check_symlink_confined_for_data_dir (preventing POSIX lstat dereference bypass).
    let escape_trailing_slash = PathBuf::from(format!("{}/", base.join("hop1_out").display()));
    let escape_trailing_dot = PathBuf::from(format!("{}/.", base.join("hop1_out").display()));
    assert!(is_access_denied_error(
        &check_symlink_confined_for_data_dir(
            Some(&data_dir),
            &escape_trailing_slash,
            &allowed_roots
        )
        .unwrap_err()
        .to_string()
    ));
    assert!(is_access_denied_error(
        &check_symlink_confined_for_data_dir(Some(&data_dir), &escape_trailing_dot, &allowed_roots)
            .unwrap_err()
            .to_string()
    ));

    // Trailing slash on a confined symlink reports Ok(true) instead of Ok(false).
    let in_trailing_slash = PathBuf::from(format!("{}/", base.join("hop1_in").display()));
    assert!(check_symlink_confined_for_data_dir(
        Some(&data_dir),
        &in_trailing_slash,
        &allowed_roots
    )
    .unwrap());

    // Non-UTF-8 Unix paths with trailing '/' and '/.' are stripped cleanly.
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let non_utf8_with_dot = std::path::Path::new(OsStr::from_bytes(b"/tmp/bad\xfflink/./"));
    let stripped_non_utf8 = super::strip_trailing_separators(non_utf8_with_dot);
    assert_eq!(
        stripped_non_utf8.as_os_str().as_bytes(),
        b"/tmp/bad\xfflink"
    );
}

#[test]
fn test_control_characters_rejected_across_local_path_validators() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("allowed");
    std::fs::create_dir_all(&base).unwrap();
    let canon_base = canonicalize_clean(&base).unwrap();
    let policy = LocalConfinementPolicy::new(None, vec![canon_base.clone()]);
    let allowed_roots = vec![canon_base.clone()];

    for suffix in ["bad\npath", "bad\rpath", "bad\x1bpath", "bad\0path"] {
        let raw = format!("{}/{}", canon_base.display(), suffix);
        assert!(is_access_denied_error(
            &validate_local_root_with_policy(&policy, &raw, false)
                .unwrap_err()
                .to_string()
        ));
        assert!(is_access_denied_error(
            &validate_log_dir_with_policy(&policy, &raw, None)
                .unwrap_err()
                .to_string()
        ));
        assert!(is_access_denied_error(
            &resolve_allowed_existing_path_with_roots_for_data_dir(None, &raw, &allowed_roots)
                .unwrap_err()
                .to_string()
        ));
        assert!(is_access_denied_error(
            &resolve_allowed_target_path_with_roots_for_data_dir(None, &raw, &allowed_roots)
                .unwrap_err()
                .to_string()
        ));
        assert!(is_access_denied_error(
            &resolve_allowed_existing_mutation_path_with_roots_for_data_dir(
                None,
                &raw,
                &allowed_roots
            )
            .unwrap_err()
            .to_string()
        ));
    }
}
