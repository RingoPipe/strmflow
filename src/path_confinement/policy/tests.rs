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
