use std::path::Path;

#[test]
fn ui_dist_env_resolves_real_dir_or_out_dir_fallback() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo_ui_dist = manifest_dir.join("web").join("dist");
    let configured_ui_dist = Path::new(env!("STRMFLOW_UI_DIST"));

    assert!(
        configured_ui_dist.is_dir(),
        "STRMFLOW_UI_DIST should point to an existing directory: {}",
        configured_ui_dist.display()
    );

    if repo_ui_dist.is_dir() {
        assert_eq!(
            configured_ui_dist,
            repo_ui_dist.as_path(),
            "STRMFLOW_UI_DIST should point to web/dist when frontend assets exist"
        );
    } else {
        assert!(
            !repo_ui_dist.exists(),
            "build.rs must not create web/dist inside the source tree"
        );
        assert_ne!(
            configured_ui_dist,
            repo_ui_dist.as_path(),
            "STRMFLOW_UI_DIST should use an OUT_DIR fallback when web/dist is absent"
        );
        assert!(
            configured_ui_dist.ends_with("ui-dist-fallback"),
            "expected OUT_DIR fallback directory, got {}",
            configured_ui_dist.display()
        );
    }
}
