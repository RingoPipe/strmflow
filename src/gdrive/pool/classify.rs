#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolErrorKind {
    RateLimited,
    DailyQuota,
    DownloadQuota,
    AuthDead,
    DriveDenied,
    WriteDenied,
    NotFound,
    Transient,
    Fatal,
}

impl PoolErrorKind {
    /// Maps this error kind to its bounded Prometheus `kind` label value.
    pub const fn as_metric_label(self) -> &'static str {
        match self {
            Self::RateLimited => "rate_limited",
            Self::DailyQuota => "daily_quota",
            Self::DownloadQuota => "download_quota",
            Self::AuthDead => "auth_dead",
            Self::DriveDenied => "drive_denied",
            Self::WriteDenied => "write_denied",
            Self::NotFound => "not_found",
            Self::Transient => "transient",
            Self::Fatal => "fatal",
        }
    }
}

pub fn classify_error(err_msg: &str) -> PoolErrorKind {
    classify_error_for_op(err_msg, false)
}

/// Classifies errors for drive-scoped calls (such as `startPageToken`, shard pulls,
/// and drive role probes) where HTTP 404 / `teamDriveFileNotFound` indicates lost drive access.
pub fn classify_drive_scoped_error(err_msg: &str) -> PoolErrorKind {
    match classify_error(err_msg) {
        PoolErrorKind::NotFound => PoolErrorKind::DriveDenied,
        other => other,
    }
}

pub(super) fn is_not_found_error(err_msg: &str) -> bool {
    let low = err_msg.to_ascii_lowercase();
    low.contains("http 404") || low.contains("(404") || low.contains("teamdrivefilenotfound")
}

pub fn classify_error_for_op(err_msg: &str, require_write: bool) -> PoolErrorKind {
    let low = err_msg.to_ascii_lowercase();
    if low.contains("invalid_grant")
        || low.contains("unauthorized_client")
        || low.contains("invalid_client")
        || low.contains("token refresh failed (400")
        || low.contains("token refresh failed (401")
        || low.contains("http 401")
        || low.contains("(401")
        || low.contains("令牌刷新失败 (http 400")
        || low.contains("令牌刷新失败 (http 401")
    {
        return PoolErrorKind::AuthDead;
    }
    if low.contains("downloadquotaexceeded") {
        return PoolErrorKind::DownloadQuota;
    }
    if low.contains("dailylimitexceeded") {
        return PoolErrorKind::DailyQuota;
    }
    if low.contains("ratelimitexceeded")
        || low.contains("userratelimitexceeded")
        || low.contains("http 429")
        || low.contains("(429")
    {
        return PoolErrorKind::RateLimited;
    }
    let is_forbidden = low.contains("http 403")
        || low.contains("(403")
        || low.contains("insufficientfilepermissions");
    let is_not_found =
        low.contains("http 404") || low.contains("(404") || low.contains("teamdrivefilenotfound");
    if require_write {
        if is_forbidden {
            return PoolErrorKind::WriteDenied;
        }
        // Write HTTP 404 (missing file or expired upload session) must not poison drive state.
        if is_not_found {
            return PoolErrorKind::Fatal;
        }
    } else {
        if is_forbidden {
            return PoolErrorKind::DriveDenied;
        }
        if is_not_found {
            return PoolErrorKind::NotFound;
        }
    }
    if low.contains("http 5")
        || low.contains("(500")
        || low.contains("(502")
        || low.contains("(503")
        || low.contains("(504")
        || low.contains("timed out")
        || low.contains("timeout")
        || low.contains("connection")
        || low.contains("interrupted")
        || low.contains("unexpected eof")
        || low.contains("incomplete")
        || low.contains("reset by peer")
        || low.contains("broken pipe")
        || low.contains("network error")
        || low.contains("error sending request")
        || low.contains("网络错误")
        || low.contains("流式下载")
        || low.contains("意外到达末尾")
        || low.contains("不完整")
        || low.contains("超时")
        || low.contains("连接重置")
        || low.contains("连接断开")
    {
        return PoolErrorKind::Transient;
    }
    PoolErrorKind::Fatal
}
