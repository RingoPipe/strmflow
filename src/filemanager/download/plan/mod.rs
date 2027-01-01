mod cloud;
mod local;

use self::cloud::collect_cloud_archive_entries;
use self::local::collect_local_archive_entries;
use super::helpers::{sanitize_archive_base_name, should_use_zip64};
use super::tar::try_build_tar_virtual_layout;
use super::{FmArchiveFormat, PreparedArchivePlan};
use crate::engine::SyncCoordinator;
use crate::filemanager::types::FmDownloadArchiveReq;
use anyhow::{bail, Result};
use std::sync::Arc;

pub async fn prepare_archive_plan(
    coord: &SyncCoordinator,
    req: &FmDownloadArchiveReq,
) -> Result<PreparedArchivePlan> {
    if req.item_ids.is_empty() {
        bail!("请先选择至少一个文件或文件夹");
    }
    let format = FmArchiveFormat::parse(&req.format)?;
    let (entries, total_bytes, first_label, cloud_ctx) = if req.medium == "local" {
        let (entries, sum_bytes, first_name) =
            collect_local_archive_entries(coord, req.item_ids.clone()).await?;
        (entries, sum_bytes, first_name, None)
    } else {
        let (drive, acc, cloud_entries, sum_bytes, first_name) = collect_cloud_archive_entries(
            coord,
            req.drive_id.trim().to_string(),
            req.item_ids.clone(),
        )
        .await?;
        (cloud_entries, sum_bytes, first_name, Some((drive, acc)))
    };

    if entries.is_empty() {
        bail!("所选项目中没有可下载的文件（空目录无法打包）");
    }
    let use_zip64 = matches!(format, FmArchiveFormat::Zip | FmArchiveFormat::ZipStore)
        && should_use_zip64(&entries);
    let created_mtime = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let filename = resolve_archive_filename(
        req.archive_name.as_deref(),
        &first_label,
        req.item_ids.len(),
        format,
    );
    let tar_layout = if format == FmArchiveFormat::Tar {
        Some(Arc::new(try_build_tar_virtual_layout(
            &entries,
            created_mtime,
        )?))
    } else {
        None
    };

    Ok(PreparedArchivePlan {
        filename,
        format,
        file_count: entries.len(),
        total_bytes,
        use_zip64,
        created_mtime,
        cloud_ctx,
        entries,
        tar_layout,
    })
}

fn resolve_archive_filename(
    archive_name: Option<&str>,
    first_label: &str,
    item_count: usize,
    format: FmArchiveFormat,
) -> String {
    let base_name = archive_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(sanitize_archive_base_name)
        .unwrap_or_else(|| {
            if item_count == 1 {
                sanitize_archive_base_name(first_label)
            } else {
                format!(
                    "{}_等{}项",
                    sanitize_archive_base_name(first_label),
                    item_count
                )
            }
        });
    format!("{}.{}", base_name, format.ext())
}

#[cfg(test)]
mod tests {
    use super::resolve_archive_filename;
    use crate::filemanager::download::FmArchiveFormat;

    #[test]
    fn resolve_archive_filename_prefers_trimmed_explicit_name() {
        assert_eq!(
            resolve_archive_filename(Some("  my_pack  "), "ignored.mkv", 3, FmArchiveFormat::Zip),
            "my_pack.zip"
        );
        assert_eq!(
            resolve_archive_filename(Some("   "), "movie.mkv", 1, FmArchiveFormat::TarGz),
            "movie.mkv.tar.gz"
        );
    }

    #[test]
    fn resolve_archive_filename_formats_single_and_multi_item_fallbacks() {
        assert_eq!(
            resolve_archive_filename(None, "season1", 1, FmArchiveFormat::Tar),
            "season1.tar"
        );
        assert_eq!(
            resolve_archive_filename(None, "season1", 4, FmArchiveFormat::ZipStore),
            "season1_等4项.zip"
        );
    }
}
