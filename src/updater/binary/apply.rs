use super::archive::extract_binary_from_archive;
use super::assets::{find_expected_sha256, verify_sha256_hex};
use super::cleanup::{SyncTempDirGuard, TempDirGuard, SELF_UPDATE_TEMP_DIR_PREFIX};
use super::download::{
    download_file_with_sha256_cancellable, download_text_with_limit_cancellable,
    wait_shutdown_signal, MAX_ARCHIVE_BYTES, MAX_CHECKSUMS_BYTES,
};
use super::swap::{
    replace_executable_atomically, resolve_canonical_current_exe, smoke_test_binary,
};
use crate::outbound::OutboundPolicy;
use anyhow::{anyhow, bail, Context, Result};
use std::time::Instant;

fn validate_asset_filename(asset_name: &str) -> Result<String> {
    if asset_name.is_empty()
        || asset_name == "."
        || asset_name == ".."
        || asset_name.contains(['/', '\\', '\0'])
        || asset_name.chars().any(|c| c.is_control())
    {
        bail!("无效的更新包文件名: {}", asset_name);
    }
    Ok(asset_name.to_string())
}

#[derive(Clone, Copy)]
pub struct BinaryUpdateSpec<'a> {
    pub asset_name: &'a str,
    pub asset_url: &'a str,
    pub checksums_url: &'a str,
    pub binary_name: &'a str,
}

pub async fn apply_native_binary_update(
    client: &reqwest::Client,
    policy: &OutboundPolicy,
    asset_name: &str,
    asset_url: &str,
    checksums_url: &str,
    binary_name: &str,
) -> Result<String> {
    apply_native_binary_update_with_cancel(
        client,
        policy,
        BinaryUpdateSpec {
            asset_name,
            asset_url,
            checksums_url,
            binary_name,
        },
        None,
    )
    .await
}

async fn fetch_update_responses(
    client: &reqwest::Client,
    validated_checksums_url: reqwest::Url,
    validated_asset_url: reqwest::Url,
    asset_name: &str,
    shutdown_rx: &mut Option<tokio::sync::watch::Receiver<bool>>,
) -> Result<(String, reqwest::Response)> {
    let sums_resp = tokio::select! {
        biased;
        () = wait_shutdown_signal(shutdown_rx) => {
            bail!("服务正在关闭，已取消二进制自更新");
        }
        res = client.get(validated_checksums_url).send() => {
            res.map_err(|e| super::super::format_request_error("下载 SHA256SUMS.txt 失败", e))?
        }
    };
    if !sums_resp.status().is_success() {
        bail!(
            "下载 SHA256SUMS.txt 失败 (HTTP {})",
            sums_resp.status().as_u16()
        );
    }
    let sums_text = download_text_with_limit_cancellable(
        sums_resp,
        MAX_CHECKSUMS_BYTES,
        "SHA256SUMS.txt",
        shutdown_rx,
    )
    .await?;
    let _ = find_expected_sha256(&sums_text, asset_name)?;

    let asset_resp = tokio::select! {
        biased;
        () = wait_shutdown_signal(shutdown_rx) => {
            bail!("服务正在关闭，已取消二进制自更新");
        }
        res = client.get(validated_asset_url).send() => {
            res.map_err(|e| {
                super::super::format_request_error(&format!("下载更新包 {} 失败", asset_name), e)
            })?
        }
    };
    if !asset_resp.status().is_success() {
        bail!(
            "下载更新包 {} 失败 (HTTP {})",
            asset_name,
            asset_resp.status().as_u16()
        );
    }
    Ok((sums_text, asset_resp))
}

pub async fn apply_native_binary_update_with_cancel(
    client: &reqwest::Client,
    policy: &OutboundPolicy,
    spec: BinaryUpdateSpec<'_>,
    mut shutdown_rx: Option<tokio::sync::watch::Receiver<bool>>,
) -> Result<String> {
    let BinaryUpdateSpec {
        asset_name,
        asset_url,
        checksums_url,
        binary_name,
    } = spec;
    if shutdown_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
        bail!("服务正在关闭，已取消二进制自更新");
    }
    let started = Instant::now();
    tracing::info!(
        component = "binary_updater",
        stage = "start",
        asset_name = %asset_name,
        "Starting native binary self-update"
    );

    let validated_checksums_url = policy
        .validate_url(checksums_url)
        .map_err(|e| anyhow!("SHA256SUMS.txt 下载地址无效: {}", e))?;
    let validated_asset_url = policy
        .validate_url(asset_url)
        .map_err(|e| anyhow!("更新包 {} 下载地址无效: {}", asset_name, e))?;

    let safe_asset_name = validate_asset_filename(asset_name)?;

    let current_exe = resolve_canonical_current_exe()?;

    let (sums_text, asset_resp) = fetch_update_responses(
        client,
        validated_checksums_url,
        validated_asset_url,
        &safe_asset_name,
        &mut shutdown_rx,
    )
    .await?;

    let tmp_dir = std::env::temp_dir().join(format!(
        "{}{}",
        SELF_UPDATE_TEMP_DIR_PREFIX,
        uuid::Uuid::new_v4().simple()
    ));
    tokio::fs::create_dir_all(&tmp_dir)
        .await
        .with_context(|| format!("创建更新临时目录失败: {}", tmp_dir.display()))?;
    let mut tmp_dir_guard = TempDirGuard::new(tmp_dir.clone());

    let archive_path = tmp_dir.join(&safe_asset_name);
    let download_and_verify = async {
        let actual_hex = download_file_with_sha256_cancellable(
            asset_resp,
            &archive_path,
            MAX_ARCHIVE_BYTES,
            &format!("更新包 {}", asset_name),
            &mut shutdown_rx,
        )
        .await?;
        verify_sha256_hex(&sums_text, asset_name, &actual_hex)?;
        Ok::<(), anyhow::Error>(())
    }
    .await;

    if let Err(err) = download_and_verify {
        tracing::warn!(
            component = "binary_updater",
            stage = "download_and_verify",
            asset_name = %asset_name,
            duration_ms = started.elapsed().as_millis() as u64,
            error = %err,
            "Native binary download or SHA-256 verification failed"
        );
        let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
        tmp_dir_guard.disarm();
        return Err(err);
    }

    if shutdown_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
        let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
        tmp_dir_guard.disarm();
        bail!("服务正在关闭，已取消二进制自更新");
    }

    // Transfer temp-dir cleanup ownership into the blocking task so dropping the outer
    // future cannot delete tmp_dir concurrently with extraction, smoke test, or swap.
    let blocking_dir_guard = SyncTempDirGuard(tmp_dir.clone());
    tmp_dir_guard.disarm();

    let binary_name_owned = binary_name.to_string();
    let exe_clone = current_exe.clone();
    let swap_res = tokio::task::spawn_blocking(move || -> Result<()> {
        let _blocking_dir_guard = blocking_dir_guard;
        let extract_dir = tmp_dir.join("extracted");
        let new_bin = extract_binary_from_archive(&archive_path, &extract_dir, &binary_name_owned)?;
        let version_line = smoke_test_binary(&new_bin)?;
        tracing::info!(
            component = "binary_updater",
            stage = "smoke_test",
            binary = %new_bin.display(),
            version_output = %version_line,
            "Verified extracted binary with --version smoke test"
        );
        replace_executable_atomically(&exe_clone, &new_bin)?;
        Ok(())
    })
    .await
    .map_err(|e| anyhow!("二进制替换任务异常中断: {}", e))?;

    if let Err(err) = swap_res {
        tracing::warn!(
            component = "binary_updater",
            stage = "replace_binary",
            asset_name = %asset_name,
            duration_ms = started.elapsed().as_millis() as u64,
            error = %err,
            "Native binary extraction, smoke test, or atomic swap failed"
        );
        return Err(err);
    }

    tracing::info!(
        component = "binary_updater",
        stage = "completed",
        asset_name = %asset_name,
        target_exe = %current_exe.display(),
        duration_ms = started.elapsed().as_millis() as u64,
        "Replaced native binary after SHA-256 and smoke test verification"
    );

    Ok(format!(
        "已完成 SHA-256 校验与自检并替换二进制文件（{}），服务即将优雅重启切换至新版本",
        current_exe.display()
    ))
}
