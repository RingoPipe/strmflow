use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gdrive) enum AbortReason {
    UserCancelled,
    PeerAborted,
}

#[derive(Clone, Copy, Default)]
pub(in crate::gdrive) struct RequestAbortCtx<'a> {
    pub(in crate::gdrive) control: Option<&'a crate::job_control::JobControl>,
    pub(in crate::gdrive) done_flag: Option<&'a AtomicBool>,
    pub(in crate::gdrive) done_notify: Option<&'a tokio::sync::Notify>,
}

impl<'a> RequestAbortCtx<'a> {
    pub(in crate::gdrive) fn from_control(
        control: Option<&'a crate::job_control::JobControl>,
    ) -> Self {
        Self {
            control,
            done_flag: None,
            done_notify: None,
        }
    }

    pub(in crate::gdrive) fn new(
        control: Option<&'a crate::job_control::JobControl>,
        done_flag: Option<&'a AtomicBool>,
        done_notify: Option<&'a tokio::sync::Notify>,
    ) -> Self {
        Self {
            control,
            done_flag,
            done_notify,
        }
    }

    pub(in crate::gdrive) fn is_active(&self) -> bool {
        self.control.is_some() || self.done_flag.is_some()
    }

    pub(in crate::gdrive) fn check_aborted(&self) -> Option<AbortReason> {
        if self.control.is_some_and(|c| c.is_cancelled()) {
            return Some(AbortReason::UserCancelled);
        }
        if self.done_flag.is_some_and(|f| f.load(Ordering::SeqCst)) {
            return Some(AbortReason::PeerAborted);
        }
        None
    }

    async fn wait_done_flag(flag: &AtomicBool, notify: Option<&tokio::sync::Notify>) {
        loop {
            if flag.load(Ordering::SeqCst) {
                return;
            }
            if let Some(n) = notify {
                let notified = n.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if flag.load(Ordering::SeqCst) {
                    return;
                }
                notified.await;
            } else {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }

    pub(in crate::gdrive) async fn wait_aborted(&self) -> AbortReason {
        if let Some(reason) = self.check_aborted() {
            return reason;
        }
        match (self.control, self.done_flag) {
            (Some(ctrl), Some(flag)) => {
                tokio::select! {
                    biased;
                    _ = ctrl.cancelled() => AbortReason::UserCancelled,
                    _ = Self::wait_done_flag(flag, self.done_notify) => {
                        if ctrl.is_cancelled() {
                            AbortReason::UserCancelled
                        } else {
                            AbortReason::PeerAborted
                        }
                    }
                }
            }
            (Some(ctrl), None) => {
                ctrl.cancelled().await;
                AbortReason::UserCancelled
            }
            (None, Some(flag)) => {
                Self::wait_done_flag(flag, self.done_notify).await;
                AbortReason::PeerAborted
            }
            (None, None) => std::future::pending().await,
        }
    }

    pub(in crate::gdrive) async fn sleep_interruptible(
        &self,
        dur: Duration,
    ) -> Option<AbortReason> {
        if let Some(reason) = self.check_aborted() {
            return Some(reason);
        }
        if dur.is_zero() {
            return None;
        }
        if !self.is_active() {
            tokio::time::sleep(dur).await;
            return None;
        }
        tokio::select! {
            biased;
            reason = self.wait_aborted() => Some(reason),
            _ = tokio::time::sleep(dur) => None,
        }
    }
}

pub(in crate::gdrive) enum ControlledJsonOutcome {
    Value(serde_json::Value),
    Aborted(AbortReason),
}

pub(in crate::gdrive) enum ControlledTokenOutcome {
    Token(String),
    Aborted(AbortReason),
}
