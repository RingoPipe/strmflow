mod chunk;
mod empty;
mod reconcile;
mod session;

use self::chunk::ChunkSendOutcome;
use super::GdriveDriveClient;
use crate::job_control::JobControl;
use crate::models::{CloudNode, GoogleAccount};
use anyhow::{bail, Context, Result};
use std::path::Path;
use tokio::io::AsyncReadExt;

pub const RESUMABLE_UPLOAD_CHUNK_SIZE: usize = 8 * 1024 * 1024;
pub(super) const MAX_RESUMABLE_UPLOAD_CHUNK_SIZE: usize = 64 * 1024 * 1024;
pub(super) const RESUMABLE_CHUNK_MAX_RETRIES: u32 = 5;
pub(super) const RESUMABLE_MAX_STALL_RETRIES: u32 = 3;

#[derive(Clone, Copy)]
pub struct ResumableUploadSpec<'a> {
    pub drive_id: &'a str,
    pub parent_id: &'a str,
    pub existing_file_id: Option<&'a str>,
    pub file_name: &'a str,
    pub source_path: &'a Path,
    pub control: Option<&'a JobControl>,
}

pub(in crate::gdrive) struct ResumableUploadRequest<'a> {
    pub(in crate::gdrive) init_url: &'a str,
    pub(in crate::gdrive) drive_id: &'a str,
    pub(in crate::gdrive) parent_id: &'a str,
    pub(in crate::gdrive) existing_file_id: Option<&'a str>,
    pub(in crate::gdrive) file_name: &'a str,
    pub(in crate::gdrive) source_path: &'a Path,
    pub(in crate::gdrive) chunk_size: usize,
    pub(in crate::gdrive) control: Option<&'a JobControl>,
}

impl GdriveDriveClient<'_> {
    /// Streams a local file to Google Drive using the Resumable Upload protocol in fixed-size chunks
    /// (default 8 MiB), avoiding full-file buffering in RAM.
    /// Strictly guarded by `account.read_only_lock`.
    pub async fn upload_file_resumable(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        parent_id: &str,
        existing_file_id: Option<&str>,
        file_name: &str,
        source_path: &Path,
    ) -> Result<CloudNode> {
        self.upload_file_resumable_controlled(
            acc,
            ResumableUploadSpec {
                drive_id,
                parent_id,
                existing_file_id,
                file_name,
                source_path,
                control: None,
            },
        )
        .await
    }

    pub async fn upload_file_resumable_controlled(
        &self,
        acc: &GoogleAccount,
        spec: ResumableUploadSpec<'_>,
    ) -> Result<CloudNode> {
        let init_url = if let Some(fid) = spec.existing_file_id {
            let safe_fid = crate::gdrive::drive::validate_and_encode_drive_id(fid, "file_id")?;
            self.inner.api_url(&format!(
                "/upload/drive/v3/files/{}?uploadType=resumable&supportsAllDrives=true&fields=id,name,parents,mimeType,size,md5Checksum,modifiedTime",
                safe_fid
            ))
        } else {
            self.inner.api_url(
                "/upload/drive/v3/files?uploadType=resumable&supportsAllDrives=true&fields=id,name,parents,mimeType,size,md5Checksum,modifiedTime",
            )
        };
        self.upload_file_resumable_to_url(
            acc,
            ResumableUploadRequest {
                init_url: &init_url,
                drive_id: spec.drive_id,
                parent_id: spec.parent_id,
                existing_file_id: spec.existing_file_id,
                file_name: spec.file_name,
                source_path: spec.source_path,
                chunk_size: RESUMABLE_UPLOAD_CHUNK_SIZE,
                control: spec.control,
            },
        )
        .await
    }

    pub(in crate::gdrive) async fn upload_file_resumable_to_url(
        &self,
        acc: &GoogleAccount,
        req: ResumableUploadRequest<'_>,
    ) -> Result<CloudNode> {
        if acc.read_only_lock {
            bail!(
                "账号 '{}' 已开启只读保护 (read_only_lock)，禁止向 Google Drive 上传文件。请先在账号管理中关闭只读保护或换绑读写账号。",
                acc.name
            );
        }

        let mut file = tokio::fs::File::open(req.source_path)
            .await
            .with_context(|| format!("打开本地文件 '{}' 失败", req.source_path.display()))?;
        let total_size = file.metadata().await?.len();
        let mime = mime_guess::from_path(req.file_name)
            .first_or_octet_stream()
            .essence_str()
            .to_string();

        let mut session = self
            .initiate_resumable_session(acc, &req, mime, total_size)
            .await?;

        if total_size == 0 {
            return self.upload_empty_file(&mut session).await;
        }

        let eff_chunk = req.chunk_size.clamp(1, MAX_RESUMABLE_UPLOAD_CHUNK_SIZE);
        while session.offset < session.total_size {
            if req.control.is_some_and(|c| c.is_cancelled()) {
                bail!("任务已取消");
            }
            let to_read = (session.total_size - session.offset).min(eff_chunk as u64) as usize;
            let mut chunk = vec![0u8; to_read];
            let mut filled = 0usize;
            while filled < to_read {
                let n = file.read(&mut chunk[filled..]).await?;
                if n == 0 {
                    break;
                }
                filled += n;
            }
            if filled == 0 {
                bail!(
                    "读取本地文件 '{}' 时意外到达文件末尾（偏移 {}/{}）",
                    req.source_path.display(),
                    session.offset,
                    session.total_size
                );
            }
            chunk.truncate(filled);
            let chunk_bytes = axum::body::Bytes::from(chunk);

            if let ChunkSendOutcome::Completed(node) = self
                .send_resumable_chunk(&mut session, &mut file, chunk_bytes)
                .await?
            {
                return Ok(*node);
            }
        }

        bail!("断点续传结束但未收到完成响应")
    }
}
