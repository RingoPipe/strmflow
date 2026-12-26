use anyhow::{bail, Result};
use sha2::{Digest, Sha256};

/// Returns the preferred (and legacy fallback) GitHub Release archive suffixes plus the
/// extracted binary filename for the given Rust `std::env::consts::{OS, ARCH}` pair.
pub fn release_asset_spec_for(
    os: &str,
    arch: &str,
) -> Option<(&'static [&'static str], &'static str)> {
    match (os, arch) {
        ("linux", "x86_64") => Some((
            &["-linux-amd64.tar.gz", "-x86_64-unknown-linux-gnu.tar.gz"],
            "strmflow",
        )),
        ("linux", "aarch64") => Some((
            &["-linux-arm64.tar.gz", "-aarch64-unknown-linux-gnu.tar.gz"],
            "strmflow",
        )),
        ("windows", "x86_64") => Some((
            &["-windows-amd64.zip", "-x86_64-pc-windows-msvc.zip"],
            "strmflow.exe",
        )),
        ("macos", "aarch64") => Some((
            &["-macos-arm64.tar.gz", "-aarch64-apple-darwin.tar.gz"],
            "strmflow",
        )),
        ("macos", "x86_64") => Some((
            &["-macos-amd64.tar.gz", "-x86_64-apple-darwin.tar.gz"],
            "strmflow",
        )),
        _ => None,
    }
}

/// Returns the preferred (and legacy fallback) GitHub Release archive suffixes plus the
/// extracted binary filename for the current OS/architecture.
pub fn current_release_asset_spec() -> Option<(&'static [&'static str], &'static str)> {
    release_asset_spec_for(std::env::consts::OS, std::env::consts::ARCH)
}

/// Looks up the expected lowercase SHA-256 hex digest for `filename` in `SHA256SUMS.txt`.
pub(super) fn find_expected_sha256(sums_text: &str, filename: &str) -> Result<String> {
    let expected = sums_text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?.trim();
        let name = parts
            .next()?
            .trim()
            .trim_start_matches('*')
            .trim_start_matches("./");
        if name == filename && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            Some(hash.to_ascii_lowercase())
        } else {
            None
        }
    });

    match expected {
        Some(expected_hex) => Ok(expected_hex),
        None => bail!("SHA256SUMS.txt 中未找到 {} 的校验记录", filename),
    }
}

/// Verifies a precomputed lowercase SHA-256 hex digest against the matching `filename` entry
/// in `SHA256SUMS.txt`.
pub(crate) fn verify_sha256_hex(sums_text: &str, filename: &str, actual_hex: &str) -> Result<()> {
    let expected_hex = find_expected_sha256(sums_text, filename)?;
    let normalized_actual = actual_hex.trim().to_ascii_lowercase();
    if normalized_actual != expected_hex {
        bail!(
            "安装包 {} SHA-256 校验失败（期望 {}，实际 {}）",
            filename,
            expected_hex,
            normalized_actual
        );
    }
    Ok(())
}

/// Verifies `actual_bytes` against the matching `filename` entry in `SHA256SUMS.txt`.
pub fn verify_sha256_sums(sums_text: &str, filename: &str, actual_bytes: &[u8]) -> Result<()> {
    let mut hasher = Sha256::new();
    hasher.update(actual_bytes);
    let actual_hex = format!("{:x}", hasher.finalize());
    verify_sha256_hex(sums_text, filename, &actual_hex)
}
