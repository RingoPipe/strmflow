use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

fn sanitize_build_commit(raw: &str) -> Option<String> {
    let first_line = raw.lines().next()?.trim();
    if first_line.is_empty() {
        return None;
    }
    let cleaned: String = first_line
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(12)
        .collect();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn resolve_git_dir(manifest_dir: &Path) -> Option<PathBuf> {
    let dot_git = manifest_dir.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    if !dot_git.is_file() {
        return None;
    }
    // Git worktrees and submodules store a `gitdir: <path>` pointer in `.git`.
    let contents = fs::read_to_string(&dot_git).ok()?;
    let raw_dir = contents.trim().strip_prefix("gitdir:")?.trim();
    if raw_dir.is_empty() {
        return None;
    }
    let resolved = PathBuf::from(raw_dir);
    Some(if resolved.is_absolute() {
        resolved
    } else {
        manifest_dir.join(resolved)
    })
}

fn emit_git_rerun_hints(manifest_dir: &Path) {
    let Some(git_dir) = resolve_git_dir(manifest_dir) else {
        return;
    };
    let head_path = git_dir.join("HEAD");
    if !head_path.is_file() {
        return;
    }
    println!("cargo::rerun-if-changed={}", head_path.display());

    let Ok(head_contents) = fs::read_to_string(&head_path) else {
        return;
    };
    let Some(ref_rel) = head_contents
        .trim()
        .strip_prefix("ref:")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return;
    };

    let common_dir = fs::read_to_string(git_dir.join("commondir"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(|raw| {
            let p = PathBuf::from(raw);
            if p.is_absolute() {
                p
            } else {
                git_dir.join(p)
            }
        });

    let ref_candidates = [
        Some(git_dir.join(ref_rel)),
        common_dir.as_ref().map(|d| d.join(ref_rel)),
    ];
    for candidate in ref_candidates.into_iter().flatten() {
        if candidate.is_file() {
            println!("cargo::rerun-if-changed={}", candidate.display());
            return;
        }
    }

    let packed_candidates = [
        Some(git_dir.join("packed-refs")),
        common_dir.as_ref().map(|d| d.join("packed-refs")),
    ];
    for candidate in packed_candidates.into_iter().flatten() {
        if candidate.is_file() {
            println!("cargo::rerun-if-changed={}", candidate.display());
            return;
        }
    }
}

fn emit_build_metadata(manifest_dir: &Path) {
    println!("cargo::rerun-if-env-changed=STRMFLOW_BUILD_COMMIT");
    println!("cargo::rerun-if-env-changed=STRMFLOW_BUILD_CHANNEL");

    let env_commit = env::var("STRMFLOW_BUILD_COMMIT")
        .ok()
        .and_then(|s| sanitize_build_commit(&s));

    let short_commit = match env_commit {
        Some(commit) => commit,
        None => {
            emit_git_rerun_hints(manifest_dir);
            process::Command::new("git")
                .current_dir(manifest_dir)
                .args(["rev-parse", "--short=7", "HEAD"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .and_then(|s| sanitize_build_commit(&s))
                .unwrap_or_else(|| "unknown".to_string())
        }
    };

    let channel = match env::var("STRMFLOW_BUILD_CHANNEL")
        .ok()
        .as_deref()
        .map(str::trim)
    {
        Some(v) if v.eq_ignore_ascii_case("dev") => "dev",
        _ => "stable",
    };

    println!("cargo::rustc-env=STRMFLOW_BUILD_COMMIT={short_commit}");
    println!("cargo::rustc-env=STRMFLOW_BUILD_CHANNEL={channel}");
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

fn emit_windows_long_path_manifest(out_dir: &Path) {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os != "windows" || target_env != "msvc" {
        return;
    }

    let manifest_path = out_dir.join("strmflow.exe.manifest");
    if fs::read_to_string(&manifest_path).ok().as_deref() != Some(WINDOWS_LONG_PATH_MANIFEST) {
        fs::write(&manifest_path, WINDOWS_LONG_PATH_MANIFEST).unwrap_or_else(|err| {
            eprintln!(
                "error: failed to write Windows application manifest '{}': {err}",
                manifest_path.display()
            );
            process::exit(1);
        });
    }

    println!("cargo::rustc-link-arg=/MANIFEST:EMBED");
    println!(
        "cargo::rustc-link-arg=/MANIFESTINPUT:{}",
        manifest_path.display()
    );
}

fn main() {
    println!("cargo::rerun-if-changed=build.rs");

    let manifest_dir = PathBuf::from(
        env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set by Cargo"),
    );
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR must be set by Cargo"));

    emit_build_metadata(&manifest_dir);
    emit_windows_long_path_manifest(&out_dir);

    let web_dir = manifest_dir.join("web");
    let ui_dist = web_dir.join("dist");
    let profile = env::var("PROFILE").unwrap_or_default();
    let is_release = profile == "release";

    if ui_dist.is_dir() {
        println!("cargo::rerun-if-changed=web/dist");
        if is_release && !ui_dist.join("index.html").is_file() {
            eprintln!(
                "error: frontend assets directory '{}' exists but is missing 'index.html' required for release builds.\n\
                 Rebuild the web UI (e.g. `cd web && pnpm install --frozen-lockfile && pnpm run build` or `./build.sh`) \
                 before running `cargo build --release`.",
                ui_dist.display()
            );
            process::exit(1);
        }
        println!("cargo::rustc-env=STRMFLOW_UI_DIST={}", ui_dist.display());
        return;
    }

    // Watch `web` when `web/dist` does not exist yet so Cargo does not treat a
    // non-existent path as always dirty on every build, while still rerunning
    // `build.rs` when `web/dist` is created.
    if web_dir.is_dir() {
        println!("cargo::rerun-if-changed=web");
    } else {
        println!("cargo::rerun-if-changed=web/dist");
    }

    if is_release {
        eprintln!(
            "error: missing frontend assets directory '{}' required for release builds.\n\
             Build the web UI first (e.g. `cd web && pnpm install --frozen-lockfile && pnpm run build` or `./build.sh`) \
             before running `cargo build --release`.",
            ui_dist.display()
        );
        process::exit(1);
    }

    let fallback_dir = out_dir.join("ui-dist-fallback");
    fs::create_dir_all(&fallback_dir).unwrap_or_else(|err| {
        eprintln!(
            "error: failed to create fallback UI assets directory '{}': {err}",
            fallback_dir.display()
        );
        process::exit(1);
    });

    println!(
        "cargo::rustc-env=STRMFLOW_UI_DIST={}",
        fallback_dir.display()
    );
}
