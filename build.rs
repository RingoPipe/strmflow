use std::env;
use std::fs;
use std::path::PathBuf;
use std::process;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    let manifest_dir = PathBuf::from(
        env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set by Cargo"),
    );
    let ui_dist = manifest_dir.join("web").join("dist");

    if ui_dist.is_dir() {
        println!("cargo:rerun-if-changed=web/dist");
        println!("cargo:rustc-env=STRMFLOW_UI_DIST={}", ui_dist.display());
        return;
    }

    // Watch `web` when `web/dist` does not exist yet so Cargo does not treat a
    // non-existent path as always dirty on every build, while still rerunning
    // `build.rs` when `web/dist` is created.
    if manifest_dir.join("web").is_dir() {
        println!("cargo:rerun-if-changed=web");
    } else {
        println!("cargo:rerun-if-changed=web/dist");
    }

    let profile = env::var("PROFILE").unwrap_or_default();
    if profile == "release" {
        eprintln!(
            "error: missing frontend assets directory '{}' required for release builds.\n\
             Build the web UI first (e.g. `cd web && pnpm install && pnpm run build` or `./build.sh`) \
             before running `cargo build --release`.",
            ui_dist.display()
        );
        process::exit(1);
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR must be set by Cargo"));
    let fallback_dir = out_dir.join("ui-dist-fallback");
    fs::create_dir_all(&fallback_dir).unwrap_or_else(|err| {
        eprintln!(
            "error: failed to create fallback UI assets directory '{}': {err}",
            fallback_dir.display()
        );
        process::exit(1);
    });

    println!(
        "cargo:rustc-env=STRMFLOW_UI_DIST={}",
        fallback_dir.display()
    );
}
