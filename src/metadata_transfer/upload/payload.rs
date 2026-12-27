use crate::job_control::JobControl;
use crate::metadata_transfer::MetaUploadItem;

pub(super) enum UploadBytesOutcome {
    Bytes(Vec<u8>),
    Cancelled,
    Error(String),
}

pub(super) async fn load_upload_bytes(
    item: &mut MetaUploadItem,
    ctrl: &JobControl,
) -> UploadBytesOutcome {
    if ctrl.is_cancelled() {
        return UploadBytesOutcome::Cancelled;
    }
    if let Some(bytes) = item.preloaded_bytes.take() {
        return UploadBytesOutcome::Bytes(bytes);
    }
    let src_path = item.src.clone();
    match tokio::task::spawn_blocking(move || {
        std::fs::read(crate::path_utils::to_windows_io_path(&src_path))
    })
    .await
    {
        Ok(Ok(bytes)) => UploadBytesOutcome::Bytes(bytes),
        Ok(Err(e)) => {
            if ctrl.is_cancelled() {
                UploadBytesOutcome::Cancelled
            } else {
                UploadBytesOutcome::Error(e.to_string())
            }
        }
        Err(e) => {
            if ctrl.is_cancelled() {
                UploadBytesOutcome::Cancelled
            } else {
                UploadBytesOutcome::Error(format!("读取元数据文件任务异常: {}", e))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn make_item(src: PathBuf, preloaded_bytes: Option<Vec<u8>>) -> MetaUploadItem {
        MetaUploadItem {
            drive_id: "drv-1".into(),
            parent_id: "p-1".into(),
            existing_file_id: None,
            file_name: "movie.nfo".into(),
            rel_path: "Movies/movie.nfo".into(),
            src,
            preloaded_bytes,
        }
    }

    #[tokio::test]
    async fn test_load_upload_bytes_uses_preloaded_payload() {
        let ctrl = JobControl::new();
        let mut item = make_item(
            PathBuf::from("/nonexistent/should_not_read.nfo"),
            Some(b"<nfo>cached</nfo>".to_vec()),
        );
        match load_upload_bytes(&mut item, &ctrl).await {
            UploadBytesOutcome::Bytes(bytes) => assert_eq!(bytes, b"<nfo>cached</nfo>"),
            _ => panic!("expected preloaded bytes"),
        }
        assert!(item.preloaded_bytes.is_none());
    }

    #[tokio::test]
    async fn test_load_upload_bytes_reads_from_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("movie.nfo");
        std::fs::write(&src, b"<nfo>disk</nfo>").unwrap();

        let ctrl = JobControl::new();
        let mut item = make_item(src, None);
        match load_upload_bytes(&mut item, &ctrl).await {
            UploadBytesOutcome::Bytes(bytes) => assert_eq!(bytes, b"<nfo>disk</nfo>"),
            _ => panic!("expected disk bytes"),
        }
    }

    #[tokio::test]
    async fn test_load_upload_bytes_missing_file_respects_cancellation() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("missing.nfo");

        let ctrl = JobControl::new();
        let mut item = make_item(missing.clone(), None);
        assert!(matches!(
            load_upload_bytes(&mut item, &ctrl).await,
            UploadBytesOutcome::Error(_)
        ));

        ctrl.cancel();
        let mut cancelled_item = make_item(missing, None);
        assert!(matches!(
            load_upload_bytes(&mut cancelled_item, &ctrl).await,
            UploadBytesOutcome::Cancelled
        ));

        let mut cancelled_preloaded = make_item(
            PathBuf::from("/nonexistent/ignored.nfo"),
            Some(b"<nfo>cached</nfo>".to_vec()),
        );
        assert!(matches!(
            load_upload_bytes(&mut cancelled_preloaded, &ctrl).await,
            UploadBytesOutcome::Cancelled
        ));
        assert!(cancelled_preloaded.preloaded_bytes.is_some());
    }
}
