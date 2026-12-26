use super::super::guard::{canonicalize_clean, is_access_denied_error};
use super::{
    resolve_nonexistent_path_from_ancestor_inner, validate_local_root_with_policy,
    validate_log_dir_with_policy, validate_mount_sign_file_lexical,
    validate_mount_sign_file_with_policy, LocalConfinementPolicy, MountSignFilePolicy,
};
use std::path::PathBuf;

#[test]
fn test_mount_sign_file_lexical_validation() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let raw_data_dir = tmp.path().join("raw_data");
    let policy = MountSignFilePolicy::new(
        Some(data_dir.clone()),
        Some(raw_data_dir.clone()),
        Vec::new(),
    );
    assert!(!policy.has_operator_restrictions());

    for bad in [
        "",
        "   ",
        "bad\0file",
        "bad\nfile",
        "/media/../etc/passwd",
        "/etc/hosts",
        &data_dir.join("sign").to_string_lossy(),
        &raw_data_dir.join("sign").to_string_lossy(),
    ] {
        let err = validate_mount_sign_file_lexical(&policy, bad)
            .expect_err("expected lexical mount sign file check to reject invalid path");
        assert!(is_access_denied_error(&err.to_string()));
    }

    assert!(validate_mount_sign_file_lexical(&policy, "/media/mount.sign").is_ok());
}

#[test]
fn test_resolve_nonexistent_path_from_ancestor_and_policy_denials() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allowed = tmp.path().join("allowed");
    let outside = tmp.path().join("outside");
    let file_as_parent = allowed.join("regular_file");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allowed).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(&file_as_parent, b"content").unwrap();

    let (ancestor, resolved) = resolve_nonexistent_path_from_ancestor_inner(
        &allowed.join("new_sub/nested").to_string_lossy(),
        true,
    )
    .unwrap();
    let canon_allowed = canonicalize_clean(&allowed).unwrap();
    assert_eq!(ancestor, canon_allowed);
    assert_eq!(resolved, canon_allowed.join("new_sub/nested"));

    assert!(resolve_nonexistent_path_from_ancestor_inner(
        &file_as_parent.join("child").to_string_lossy(),
        true,
    )
    .is_err());

    let policy = LocalConfinementPolicy::new(Some(data_dir.clone()), vec![allowed.clone()]);
    let outside_err = validate_local_root_with_policy(&policy, &outside.to_string_lossy(), true)
        .expect_err("outside path must be rejected by operator allowlist");
    assert!(is_access_denied_error(&outside_err.to_string()));

    let data_err = validate_local_root_with_policy(&policy, &data_dir.to_string_lossy(), true)
        .expect_err("data_dir must be rejected as local root");
    assert!(is_access_denied_error(&data_err.to_string()));

    let empty_log_err = validate_log_dir_with_policy(&policy, "   ", None)
        .expect_err("empty log dir must be rejected");
    assert!(is_access_denied_error(&empty_log_err.to_string()));

    let sign_policy = MountSignFilePolicy::new(Some(data_dir), None, vec![allowed]);
    let sign_outside_err =
        validate_mount_sign_file_with_policy(&sign_policy, &outside.join("s").to_string_lossy())
            .expect_err("sign file outside allowlist must be rejected");
    assert!(is_access_denied_error(&sign_outside_err.to_string()));
    assert!(
        !LocalConfinementPolicy::new(None, vec![PathBuf::from("   ")]).has_operator_restrictions()
    );
}

#[test]
fn test_resolve_operator_allowed_local_bases_filters_and_deduplicates() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_a = tmp.path().join("media_a");
    let media_b = tmp.path().join("media_b");
    let regular_file = tmp.path().join("not_a_dir.txt");
    let missing_dir = tmp.path().join("does_not_exist");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_a).unwrap();
    std::fs::create_dir_all(&media_b).unwrap();
    std::fs::write(&regular_file, b"file").unwrap();

    let policy = LocalConfinementPolicy::new(
        Some(data_dir.clone()),
        vec![
            PathBuf::from(""),
            PathBuf::from("   "),
            missing_dir,
            regular_file,
            data_dir.clone(),
            tmp.path().to_path_buf(), // Ancestor of data_dir overlaps data_dir and must be filtered.
            PathBuf::from("/etc"),
            media_a.clone(),
            media_a.clone(), // Duplicate canonical root must be deduplicated.
            media_b.clone(),
        ],
    );

    let bases = policy.resolve_operator_allowed_local_bases();
    assert_eq!(bases.len(), 2);
    assert_eq!(bases[0], canonicalize_clean(&media_a).unwrap());
    assert_eq!(bases[1], canonicalize_clean(&media_b).unwrap());
}

#[test]
fn test_validate_local_root_and_log_dir_edge_cases() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allowed = tmp.path().join("allowed");
    let outside = tmp.path().join("outside");
    let regular_file = allowed.join("plain.txt");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allowed).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(&regular_file, b"ok").unwrap();

    let policy = LocalConfinementPolicy::new(Some(data_dir.clone()), vec![allowed.clone()]);

    // Empty, NUL, and protected system paths are rejected.
    for bad in ["", "   ", "bad\0path", "/etc", "/"] {
        let err = validate_local_root_with_policy(&policy, bad, false)
            .expect_err("invalid or protected local root must fail");
        assert!(is_access_denied_error(&err.to_string()));
    }

    // Existing regular file is rejected as not a directory.
    let file_err = validate_local_root_with_policy(&policy, &regular_file.to_string_lossy(), true)
        .expect_err("regular file must not be accepted as local root");
    assert!(file_err.to_string().contains("不是文件夹"));

    // Non-existent path fails when require_existing=true, succeeds when false under allowlist.
    let future_allowed = allowed.join("future_sub");
    assert!(
        validate_local_root_with_policy(&policy, &future_allowed.to_string_lossy(), true).is_err()
    );
    let resolved_future =
        validate_local_root_with_policy(&policy, &future_allowed.to_string_lossy(), false)
            .expect("non-existent subdir under allowlist must succeed when require_existing=false");
    assert_eq!(
        resolved_future,
        canonicalize_clean(&allowed).unwrap().join("future_sub")
    );

    // Non-existent path outside allowlist or inside data_dir fails closed.
    let future_outside = outside.join("sub");
    let out_err =
        validate_local_root_with_policy(&policy, &future_outside.to_string_lossy(), false)
            .expect_err("non-existent path outside allowlist must fail");
    assert!(is_access_denied_error(&out_err.to_string()));

    let future_in_data = data_dir.join("sub");
    let data_err =
        validate_local_root_with_policy(&policy, &future_in_data.to_string_lossy(), false)
            .expect_err("non-existent path under data_dir must fail");
    assert!(is_access_denied_error(&data_err.to_string()));

    // Fail closed when operator restrictions contain only invalid/non-existent roots.
    let empty_resolved_policy =
        LocalConfinementPolicy::new(Some(data_dir.clone()), vec![tmp.path().join("missing")]);
    assert!(empty_resolved_policy.has_operator_restrictions());
    let closed_err =
        validate_local_root_with_policy(&empty_resolved_policy, &allowed.to_string_lossy(), true)
            .expect_err("allowlist with zero valid dirs must fail closed");
    assert!(is_access_denied_error(&closed_err.to_string()));

    // Unrestricted policy accepts non-existent subdirs outside data_dir.
    let unrestricted = LocalConfinementPolicy::new(Some(data_dir.clone()), Vec::new());
    assert!(validate_local_root_with_policy(
        &unrestricted,
        &future_outside.to_string_lossy(),
        false
    )
    .is_ok());

    // Log dir rejects NUL byte.
    let nul_log_err = validate_log_dir_with_policy(&policy, "logs\0bad", None)
        .expect_err("log dir with NUL byte must be rejected");
    assert!(is_access_denied_error(&nul_log_err.to_string()));

    // Mount sign file under unrestricted policy passes for existing and non-existent paths.
    let open_sign_policy = MountSignFilePolicy::new(Some(data_dir), None, Vec::new());
    assert!(validate_mount_sign_file_with_policy(
        &open_sign_policy,
        &regular_file.to_string_lossy()
    )
    .is_ok());
    assert!(validate_mount_sign_file_with_policy(
        &open_sign_policy,
        &future_outside.join("mount.sign").to_string_lossy(),
    )
    .is_ok());
}

#[cfg(unix)]
#[test]
fn test_policy_rejects_symlinks_for_log_dir_and_escaping_mount_sign_file() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allowed = tmp.path().join("allowed");
    let outside = tmp.path().join("outside");
    let real_log = allowed.join("real_logs");
    let outside_sign = outside.join("secret.sign");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&real_log).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(&outside_sign, b"secret").unwrap();

    let symlink_log = allowed.join("log_link");
    symlink(&real_log, &symlink_log).unwrap();

    let policy = LocalConfinementPolicy::new(Some(data_dir.clone()), vec![allowed.clone()]);
    let err = validate_log_dir_with_policy(&policy, &symlink_log.to_string_lossy(), None)
        .expect_err("direct symlink must be rejected as log dir");
    assert!(is_access_denied_error(&err.to_string()));

    let trailing_slash = format!("{}/", symlink_log.display());
    let err_trailing = validate_log_dir_with_policy(&policy, &trailing_slash, None)
        .expect_err("direct symlink with trailing slash must be rejected as log dir");
    assert!(is_access_denied_error(&err_trailing.to_string()));

    // Escaping and dangling symlinks for mount sign files are rejected.
    let escape_link = allowed.join("escape.sign");
    let dangling_link = allowed.join("dangling.sign");
    symlink(&outside_sign, &escape_link).unwrap();
    symlink(allowed.join("missing_target"), &dangling_link).unwrap();

    let sign_policy = MountSignFilePolicy::new(Some(data_dir), None, vec![allowed]);
    let esc_err =
        validate_mount_sign_file_with_policy(&sign_policy, &escape_link.to_string_lossy())
            .expect_err("escaping sign file symlink must be rejected");
    assert!(is_access_denied_error(&esc_err.to_string()));

    let dang_err =
        validate_mount_sign_file_with_policy(&sign_policy, &dangling_link.to_string_lossy())
            .expect_err("dangling sign file symlink must be rejected");
    assert!(is_access_denied_error(&dang_err.to_string()));
}

#[test]
fn test_nonexistent_ancestor_traversal_and_default_log_dir_exact_carveout() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allowed = tmp.path().join("allowed");
    let default_logs = tmp.path().join("default_logs");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allowed).unwrap();
    std::fs::create_dir_all(&default_logs).unwrap();

    // Non-existent suffix containing `..` traversal must be rejected.
    let trav = format!("{}/missing_dir/../../outside", allowed.display());
    let trav_err = resolve_nonexistent_path_from_ancestor_inner(&trav, false)
        .expect_err("non-existent traversal suffix must fail");
    assert!(is_access_denied_error(&trav_err.to_string()));

    // Relative path with no existing ancestor must be rejected.
    let rel_err = resolve_nonexistent_path_from_ancestor_inner("no_such_rel_root_xyz/child", false)
        .expect_err("relative path without existing ancestor must fail");
    assert!(is_access_denied_error(&rel_err.to_string()));

    // default_log_dir carve-out permits the exact canonical path but not its children or siblings.
    let canon_default = canonicalize_clean(&default_logs).unwrap();
    let policy = LocalConfinementPolicy::new(Some(data_dir.clone()), vec![allowed]);
    assert_eq!(
        validate_log_dir_with_policy(
            &policy,
            &default_logs.to_string_lossy(),
            Some(&canon_default)
        )
        .unwrap(),
        canon_default
    );
    let child_err = validate_log_dir_with_policy(
        &policy,
        &default_logs.join("child").to_string_lossy(),
        Some(&canon_default),
    )
    .expect_err("child of default_log_dir must not inherit exact carve-out");
    assert!(is_access_denied_error(&child_err.to_string()));

    // Control characters in mount sign file are rejected lexically.
    let sign_policy = MountSignFilePolicy::new(Some(data_dir), None, Vec::new());
    for ctrl_path in ["/media/a\tb", "/media/a\rb", "/media/a\x1bb"] {
        let err = validate_mount_sign_file_lexical(&sign_policy, ctrl_path)
            .expect_err("control char in sign_file must be rejected");
        assert!(is_access_denied_error(&err.to_string()));
    }
}

#[cfg(unix)]
#[test]
fn test_policy_rejects_local_root_and_mount_sign_symlinks_to_protected_or_data_dir() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let data_parent = tmp.path().join("app");
    let data_dir = data_parent.join("data");
    let allowed = tmp.path().join("allowed");
    let outside = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allowed).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    let link_etc = allowed.join("link_etc");
    let link_data = allowed.join("link_data");
    let link_data_parent = allowed.join("link_data_parent");
    let link_outside = allowed.join("link_outside");
    let link_dangling = allowed.join("link_dangling");
    symlink("/etc", &link_etc).unwrap();
    symlink(&data_dir, &link_data).unwrap();
    symlink(&data_parent, &link_data_parent).unwrap();
    symlink(&outside, &link_outside).unwrap();
    symlink(allowed.join("missing_dir"), &link_dangling).unwrap();

    let policy = LocalConfinementPolicy::new(Some(data_dir.clone()), vec![allowed.clone()]);
    for bad_root in [
        link_etc.to_string_lossy().into_owned(),
        link_data.to_string_lossy().into_owned(),
        link_data_parent.to_string_lossy().into_owned(),
        link_outside.to_string_lossy().into_owned(),
        link_dangling.to_string_lossy().into_owned(),
        link_outside
            .join("future_sub")
            .to_string_lossy()
            .into_owned(),
    ] {
        let err = validate_local_root_with_policy(&policy, &bad_root, false)
            .expect_err("unsafe symlink local root must be rejected");
        assert!(
            is_access_denied_error(&err.to_string()),
            "expected access-denied for {:?}, got: {}",
            bad_root,
            err
        );
    }

    let sign_policy = MountSignFilePolicy::new(Some(data_dir), None, vec![allowed]);
    for bad_sign in [
        link_etc.join("hosts").to_string_lossy().into_owned(),
        link_etc.join("future.sign").to_string_lossy().into_owned(),
        link_data.join("future.sign").to_string_lossy().into_owned(),
        link_outside
            .join("future.sign")
            .to_string_lossy()
            .into_owned(),
    ] {
        let err = validate_mount_sign_file_with_policy(&sign_policy, &bad_sign)
            .expect_err("unsafe symlink mount sign file must be rejected");
        assert!(
            is_access_denied_error(&err.to_string()),
            "expected access-denied for {:?}, got: {}",
            bad_sign,
            err
        );
    }
}
