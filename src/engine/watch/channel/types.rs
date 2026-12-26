use super::super::renewal::should_renew_watch_channel;
use super::super::throttle::WatchDriveFingerprint;
use crate::models::DriveRecord;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchRenewalOutcome {
    Renewed,
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::engine::watch) enum WatchRenewalAttemptOutcome {
    Renewed,
    Skipped,
    CasConflict,
}

impl WatchRenewalAttemptOutcome {
    pub(in crate::engine::watch) fn into_outcome(self) -> WatchRenewalOutcome {
        match self {
            Self::Renewed => WatchRenewalOutcome::Renewed,
            Self::Skipped | Self::CasConflict => WatchRenewalOutcome::Skipped,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::engine::watch) enum WatchRenewalMode {
    DirectExpiring,
    ScheduledExpiring,
    ForceActive,
}

impl WatchRenewalMode {
    pub(in crate::engine::watch) fn enforce_throttle(self) -> bool {
        matches!(self, Self::ScheduledExpiring)
    }

    pub(in crate::engine::watch) fn matches_target(
        self,
        drive: &DriveRecord,
        now_epoch_ms: i64,
    ) -> bool {
        match self {
            Self::ForceActive => !drive.watch_channel_id.is_empty(),
            Self::DirectExpiring | Self::ScheduledExpiring => {
                should_renew_watch_channel(drive, now_epoch_ms)
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(in crate::engine::watch) struct WatchWebhookConfig<'a> {
    pub(in crate::engine::watch) public_url: &'a str,
    pub(in crate::engine::watch) gd_webhook_path: &'a str,
    pub(in crate::engine::watch) gd_webhook_secret: &'a str,
}

impl<'a> WatchWebhookConfig<'a> {
    pub(in crate::engine::watch) fn callback_url(&self) -> String {
        format!(
            "{}/{}",
            self.public_url.trim().trim_end_matches('/'),
            self.gd_webhook_path.trim().trim_start_matches('/')
        )
    }

    pub(in crate::engine::watch) fn fingerprint(
        &self,
        drive: &DriveRecord,
    ) -> WatchDriveFingerprint {
        WatchDriveFingerprint::from_state(
            drive,
            self.public_url.trim(),
            self.gd_webhook_path.trim(),
            self.gd_webhook_secret,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::WatchWebhookConfig;

    #[test]
    fn callback_url_trims_whitespace_and_slashes() {
        let cfg = WatchWebhookConfig {
            public_url: "  https://example.com///  ",
            gd_webhook_path: "  /api/webhook/gd  ",
            gd_webhook_secret: "sec",
        };
        assert_eq!(cfg.callback_url(), "https://example.com/api/webhook/gd");
    }
}
