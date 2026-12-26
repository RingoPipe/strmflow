use super::parse_file_json;
use crate::gdrive::drive::{GdriveDriveClient, TransferRetryCtx, TransferSuccessOutcome};
use crate::gdrive::http::{read_bounded_bytes, BoundedBodyError, MAX_GDRIVE_JSON_RESPONSE_BYTES};
use crate::gdrive::RequestAbortCtx;
use crate::job_control::JobControl;
use crate::models::{CloudNode, GoogleAccount};
use anyhow::{anyhow, bail, Result};
use axum::body::Bytes;
use serde_json::json;

#[derive(Clone, Copy)]
pub struct MetadataUploadSpec<'a> {
    pub drive_id: &'a str,
    pub parent_id: &'a str,
    pub existing_file_id: Option<&'a str>,
    pub file_name: &'a str,
    pub content: &'a [u8],
    pub control: Option<&'a JobControl>,
}

impl GdriveDriveClient<'_> {
    /// Uploads or overwrites a metadata file on Google Drive.
    /// Guarded by `account.read_only_lock`; never modifies video files or deletes remote files.
    pub async fn upload_metadata_file(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        parent_id: &str,
        existing_file_id: Option<&str>,
        file_name: &str,
        content: &[u8],
    ) -> Result<CloudNode> {
        self.upload_metadata_file_controlled(
            acc,
            MetadataUploadSpec {
                drive_id,
                parent_id,
                existing_file_id,
                file_name,
                content,
                control: None,
            },
        )
        .await
    }

    pub async fn upload_metadata_file_controlled(
        &self,
        acc: &GoogleAccount,
        spec: MetadataUploadSpec<'_>,
    ) -> Result<CloudNode> {
        if acc.read_only_lock {
            bail!(
                "账号 '{}' 已开启只读保护，禁止上传元数据至 Google Drive。请先在账号管理中关闭只读保护或换绑读写账号。",
                acc.name
            );
        }
        let abort_ctx = spec.control.map(|c| RequestAbortCtx::from_control(Some(c)));
        let mime = mime_guess::from_path(spec.file_name)
            .first_or_octet_stream()
            .essence_str()
            .to_string();

        let boundary = format!("strmflow_boundary_{}", uuid::Uuid::new_v4().simple());
        let meta_json = if spec.existing_file_id.is_some() {
            json!({ "name": spec.file_name })
        } else {
            json!({ "name": spec.file_name, "parents": [spec.parent_id] })
        };

        let mut raw_body = Vec::with_capacity(spec.content.len() + 512);
        raw_body.extend_from_slice(
            format!(
                "--{b}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n--{b}\r\nContent-Type: {mime}\r\n\r\n",
                b = boundary,
                meta = meta_json,
                mime = mime
            )
            .as_bytes(),
        );
        raw_body.extend_from_slice(spec.content);
        raw_body.extend_from_slice(format!("\r\n--{}--\r\n", boundary).as_bytes());
        let body = Bytes::from(raw_body);

        let content_type = format!("multipart/related; boundary={}", boundary);
        let (method_label, url) = if let Some(fid) = spec.existing_file_id {
            let safe_fid = crate::gdrive::drive::validate_and_encode_drive_id(fid, "file_id")?;
            (
                "PATCH",
                self.inner.api_url(&format!(
                    "/upload/drive/v3/files/{}?uploadType=multipart&supportsAllDrives=true&fields=id,name,parents,mimeType,size,md5Checksum,modifiedTime",
                    safe_fid
                )),
            )
        } else {
            (
                "POST",
                self.inner.api_url(
                    "/upload/drive/v3/files?uploadType=multipart&supportsAllDrives=true&fields=id,name,parents,mimeType,size,md5Checksum,modifiedTime",
                ),
            )
        };

        let client = self.inner.get_client();
        let is_patch = spec.existing_file_id.is_some();
        let network_prefix = format!("上传元数据文件 {}", spec.file_name);
        let ctx = TransferRetryCtx {
            method_label,
            operation: "upload_metadata_file",
            target_label: spec.file_name,
            http_err_prefix: "上传元数据文件失败",
            network_err_prefix: &network_prefix,
            abort_ctx,
        };

        self.execute_transfer_with_retry(
            acc,
            ctx,
            |token| {
                let client = client.clone();
                let url = url.clone();
                let content_type = content_type.clone();
                let body = body.clone();
                async move {
                    let req = if is_patch {
                        client.patch(&url)
                    } else {
                        client.post(&url)
                    };
                    req.bearer_auth(&token)
                        .header("Content-Type", &content_type)
                        .body(body)
                        .send()
                        .await
                }
            },
            |resp| async move {
                let bytes =
                    match read_bounded_bytes(resp, MAX_GDRIVE_JSON_RESPONSE_BYTES, abort_ctx).await
                    {
                        Ok(b) => b,
                        Err(BoundedBodyError::Aborted(_)) => bail!("任务已取消"),
                        Err(BoundedBodyError::TooLarge { max_bytes, actual }) => {
                            bail!(
                                "上传元数据文件 {} 响应异常: {}",
                                spec.file_name,
                                BoundedBodyError::format_too_large(max_bytes, actual)
                            );
                        }
                        Err(BoundedBodyError::Transport(e)) => {
                            return Ok(TransferSuccessOutcome::RetryNetwork(anyhow::Error::new(e)));
                        }
                    };
                let val: serde_json::Value = serde_json::from_slice(&bytes)?;
                let node = parse_file_json(&val, spec.drive_id)
                    .ok_or_else(|| anyhow!("解析已上传的元数据节点信息失败"))?;
                Ok(TransferSuccessOutcome::Done(node))
            },
        )
        .await
    }
}
