use super::{join_rel_path, safe_join_under_root, LocalConfinementPolicy, ScopedRootValidator};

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
    assert_eq!(bases[0], super::canonicalize_clean(&media_dir).unwrap());
}
