use super::super::session::ResumableUploadSession;
use super::super::RESUMABLE_MAX_STALL_RETRIES;
use super::types::{ReconcileOutcome, ResumableQueryOutcome};
use crate::gdrive::drive::GdriveDriveClient;
use crate::gdrive::http::compute_rate_limit_delay;
use crate::gdrive::ControlledTokenOutcome;
use anyhow::{bail, Context, Result};
use std::io::SeekFrom;
use tokio::io::AsyncSeekExt;

async fn apply_committed_offset(
    session: &mut ResumableUploadSession<'_>,
    file: &mut tokio::fs::File,
    committed: u64,
) -> Result<ReconcileOutcome> {
    if committed > session.total_size {
        bail!(
            "断点续传服务端返回越界偏移量 {} > {}",
            committed,
            session.total_size
        );
    }
    if committed > session.offset {
        session.stall_count = 0;
        file.seek(SeekFrom::Start(committed)).await?;
        session.offset = committed;
        Ok(ReconcileOutcome::Adjusted)
    } else if committed < session.offset {
        session.stall_count += 1;
        if session.stall_count > RESUMABLE_MAX_STALL_RETRIES {
            bail!(
                "断点续传在偏移 {}/{} 处停滞（服务端回退至 {}）",
                session.offset,
                session.total_size,
                committed
            );
        }
        file.seek(SeekFrom::Start(committed)).await?;
        session.offset = committed;
        Ok(ReconcileOutcome::Adjusted)
    } else {
        Ok(ReconcileOutcome::RetrySameChunk)
    }
}

impl GdriveDriveClient<'_> {
    pub(in crate::gdrive::drive::upload) async fn reconcile_resumable_offset(
        &self,
        session: &mut ResumableUploadSession<'_>,
        file: &mut tokio::fs::File,
    ) -> Result<ReconcileOutcome> {
        let abort_ctx = session.abort_ctx();
        let mut refreshed_auth = false;
        loop {
            match self.query_resumable_upload_offset(session).await {
                ResumableQueryOutcome::Completed(node) => {
                    return Ok(ReconcileOutcome::Completed(Box::new(node)));
                }
                ResumableQueryOutcome::CommittedOffset(committed) => {
                    return apply_committed_offset(session, file, committed).await;
                }
                ResumableQueryOutcome::SessionGone(msg) => bail!("{}", msg),
                ResumableQueryOutcome::Unauthorized => {
                    if !refreshed_auth {
                        refreshed_auth = true;
                        crate::metrics::record_gdrive_retry("PUT", "401");
                        session.token = match self
                            .inner
                            .auth()
                            .get_access_token_controlled(session.acc, true, abort_ctx)
                            .await
                            .context("断点续传查询偏移量时刷新 OAuth 令牌失败")?
                        {
                            ControlledTokenOutcome::Token(tok) => tok,
                            ControlledTokenOutcome::Aborted(_) => bail!("任务已取消"),
                        };
                        continue;
                    }
                    return Ok(ReconcileOutcome::RetrySameChunk);
                }
                ResumableQueryOutcome::RateLimited {
                    retry_after,
                    reason,
                } => {
                    crate::metrics::record_gdrive_retry("PUT", reason);
                    let local_dur = self.transfer_backoff_duration(0);
                    let dur = compute_rate_limit_delay(local_dur, retry_after);
                    if self
                        .inner
                        .sleep_retry_backoff(dur, abort_ctx)
                        .await
                        .is_some()
                    {
                        bail!("任务已取消");
                    }
                    return Ok(ReconcileOutcome::RetrySameChunk);
                }
                ResumableQueryOutcome::TransientError => {
                    return Ok(ReconcileOutcome::RetrySameChunk);
                }
                ResumableQueryOutcome::Aborted => bail!("任务已取消"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{GoogleAccount, GoogleAuthType};
    use chrono::Utc;
    use tokio::io::AsyncSeekExt;

    fn sample_account() -> GoogleAccount {
        GoogleAccount {
            id: "acc-1".to_string(),
            name: "test".to_string(),
            email: "sa@proj.iam.gserviceaccount.com".to_string(),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            oauth_scopes: String::new(),
            created_at: Utc::now(),
        }
    }

    fn make_session(
        acc: &GoogleAccount,
        offset: u64,
        total_size: u64,
    ) -> ResumableUploadSession<'_> {
        ResumableUploadSession {
            acc,
            drive_id: "drv-1",
            mime: "application/octet-stream".to_string(),
            total_size,
            client: reqwest::Client::new(),
            session_uri: "http://127.0.0.1/upload".to_string(),
            token: "tok".to_string(),
            offset,
            stall_count: 0,
            control: None,
        }
    }

    #[tokio::test]
    async fn test_apply_committed_offset_forward_equal_rollback_and_stall_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("payload.bin");
        tokio::fs::write(&path, vec![0u8; 64]).await.unwrap();
        let mut file = tokio::fs::File::open(&path).await.unwrap();

        let acc = sample_account();
        let mut session = make_session(&acc, 16, 64);
        session.stall_count = 2;

        // Forward progress resets stall_count and seeks file to committed offset.
        let forward = apply_committed_offset(&mut session, &mut file, 32)
            .await
            .unwrap();
        assert!(matches!(forward, ReconcileOutcome::Adjusted));
        assert_eq!(session.offset, 32);
        assert_eq!(session.stall_count, 0);
        assert_eq!(file.stream_position().await.unwrap(), 32);

        // Equal offset retries the same chunk without changing offset.
        let same = apply_committed_offset(&mut session, &mut file, 32)
            .await
            .unwrap();
        assert!(matches!(same, ReconcileOutcome::RetrySameChunk));
        assert_eq!(session.offset, 32);

        // Rollback increments stall_count and seeks back until RESUMABLE_MAX_STALL_RETRIES is exceeded.
        for expected_stall in 1..=RESUMABLE_MAX_STALL_RETRIES {
            session.offset = 32;
            let rolled = apply_committed_offset(&mut session, &mut file, 16)
                .await
                .unwrap();
            assert!(matches!(rolled, ReconcileOutcome::Adjusted));
            assert_eq!(session.stall_count, expected_stall);
            assert_eq!(session.offset, 16);
            assert_eq!(file.stream_position().await.unwrap(), 16);
        }

        session.offset = 32;
        let err = apply_committed_offset(&mut session, &mut file, 16)
            .await
            .err()
            .expect("exceeding max stall retries must fail");
        assert!(err.to_string().contains("停滞"));

        let oob_err = apply_committed_offset(&mut session, &mut file, 65)
            .await
            .err()
            .expect("committed offset past total_size must fail");
        assert!(oob_err.to_string().contains("越界"));
    }
}
