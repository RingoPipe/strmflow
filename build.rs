use std::env;
use std::fs;
use std::path::PathBuf;
use std::process;

fn emit_build_metadata() {
    println!("cargo:rerun-if-env-changed=STRMFLOW_BUILD_COMMIT");
    println!("cargo:rerun-if-env-changed=STRMFLOW_BUILD_CHANNEL");

    let commit = env::var("STRMFLOW_BUILD_COMMIT")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            process::Command::new("git")
                .args(["rev-parse", "--short=7", "HEAD"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "unknown".to_string());
    let short_commit = match commit.char_indices().nth(12) {
        Some((idx, _)) => &commit[..idx],
        None => commit.as_str(),
    };

    let channel = match env::var("STRMFLOW_BUILD_CHANNEL")
        .ok()
        .as_deref()
        .map(str::trim)
    {
        Some(v) if v.eq_ignore_ascii_case("dev") => "dev",
        _ => "stable",
    };

    println!("cargo:rustc-env=STRMFLOW_BUILD_COMMIT={short_commit}");
    println!("cargo:rustc-env=STRMFLOW_BUILD_CHANNEL={channel}");
}

const WINDOWS_LONG_PATH_MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
</assembly>
"#;

fn emit_windows_long_path_manifest() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os != "windows" || target_env != "msvc" {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR must be set by Cargo"));
    let manifest_path = out_dir.join("strmflow.exe.manifest");
    fs::write(&manifest_path, WINDOWS_LONG_PATH_MANIFEST).unwrap_or_else(|err| {
        eprintln!(
            "error: failed to write Windows application manifest '{}': {err}",
            manifest_path.display()
        );
        process::exit(1);
    });

    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg=/MANIFESTINPUT:{}",
        manifest_path.display()
    );
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    emit_build_metadata();
    emit_windows_long_path_manifest();

    let manifest_dir = PathBuf::from(
        env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set by Cargo"),
    );
    let web_dir = manifest_dir.join("web");
    let ui_dist = web_dir.join("dist");

    if ui_dist.is_dir() {
        println!("cargo:rerun-if-changed=web/dist");
        println!("cargo:rustc-env=STRMFLOW_UI_DIST={}", ui_dist.display());
        return;
    }

    // Watch `web` when `web/dist` does not exist yet so Cargo does not treat a
    // non-existent path as always dirty on every build, while still rerunning
    // `build.rs` when `web/dist` is created.
    if web_dir.is_dir() {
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
