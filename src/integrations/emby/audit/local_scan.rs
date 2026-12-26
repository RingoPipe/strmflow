use super::AuditInvalidStrm;
use crate::engine::SyncCoordinator;
use crate::filemanager::{
    check_blocking_fs_cancelled, run_blocking_fs_cancellable, BlockingFsTier,
};
use crate::path_confinement::{check_symlink_confined_for_data_dir, path_to_display_slash};
use crate::strm::file_ext_lower;
use anyhow::Result;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const MAX_STRM_CONTENT_BYTES: u64 = 16 * 1024;

pub(super) struct LocalStrmEntry {
    pub(super) local_path: String,
    pub(super) http_target_url: Option<String>,
}

pub(super) struct LocalStrmScanResult {
    pub(super) valid_strms: Vec<LocalStrmEntry>,
    pub(super) invalid_strms: Vec<AuditInvalidStrm>,
}

enum StrmValidation {
    ValidHttp(String),
    ValidLocalPath,
    Invalid(String),
}

fn read_bounded_strm_text(path: &Path) -> Result<String, String> {
    let file = File::open(path).map_err(|e| format!("无法读取文件: {}", e))?;
    let mut buf = String::new();
    file.take(MAX_STRM_CONTENT_BYTES)
        .read_to_string(&mut buf)
        .map_err(|e| format!("非有效 UTF-8 文本: {}", e))?;
    Ok(buf)
}

fn classify_strm_content(raw: &str) -> StrmValidation {
    let first_line = raw
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    if first_line.is_empty() {
        return StrmValidation::Invalid("文件内容为空".to_string());
    }
    let lower = first_line.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        match reqwest::Url::parse(first_line) {
            Ok(parsed) if parsed.host_str().is_some() => {
                StrmValidation::ValidHttp(parsed.to_string())
            }
            _ => StrmValidation::Invalid("URL 格式无效".to_string()),
        }
    } else if first_line.contains("://") {
        match reqwest::Url::parse(first_line) {
            Ok(_) => StrmValidation::ValidLocalPath,
            Err(_) => StrmValidation::Invalid("URI 格式无效".to_string()),
        }
    } else if first_line.starts_with('/')
        || first_line.starts_with('\\')
        || first_line.as_bytes().get(1).is_some_and(|b| *b == b':')
    {
        StrmValidation::ValidLocalPath
    } else {
        StrmValidation::Invalid("既非有效 HTTP(S) URL 也非合法绝对路径".to_string())
    }
}

pub(super) async fn scan_local_strms(
    coord: &SyncCoordinator,
    roots: Vec<PathBuf>,
    data_dir: Option<PathBuf>,
    allowed_roots: Vec<PathBuf>,
) -> Result<LocalStrmScanResult> {
    run_blocking_fs_cancellable(
        coord,
        BlockingFsTier::Bulk,
        "媒体库 STRM 体检扫描",
        move |cancel| {
            let mut valid_strms = Vec::new();
            let mut invalid_strms = Vec::new();

            for root in &roots {
                if !root.exists() {
                    continue;
                }
                for entry in WalkDir::new(root).follow_links(false).into_iter().flatten() {
                    check_blocking_fs_cancelled(&cancel, "媒体库 STRM 体检扫描")?;
                    let p = entry.path();
                    if check_symlink_confined_for_data_dir(data_dir.as_deref(), p, &allowed_roots)
                        .is_err()
                        || !entry.file_type().is_file()
                        || file_ext_lower(&entry.file_name().to_string_lossy()) != ".strm"
                    {
                        continue;
                    }
                    let display_path = path_to_display_slash(p);
                    match read_bounded_strm_text(p) {
                        Ok(raw) => match classify_strm_content(&raw) {
                            StrmValidation::ValidHttp(url) => valid_strms.push(LocalStrmEntry {
                                local_path: display_path,
                                http_target_url: Some(url),
                            }),
                            StrmValidation::ValidLocalPath => valid_strms.push(LocalStrmEntry {
                                local_path: display_path,
                                http_target_url: None,
                            }),
                            StrmValidation::Invalid(reason) => {
                                invalid_strms.push(AuditInvalidStrm {
                                    local_path: display_path,
                                    reason,
                                });
                            }
                        },
                        Err(reason) => {
                            invalid_strms.push(AuditInvalidStrm {
                                local_path: display_path,
                                reason,
                            });
                        }
                    }
                }
            }

            Ok(LocalStrmScanResult {
                valid_strms,
                invalid_strms,
            })
        },
    )
    .await
}
