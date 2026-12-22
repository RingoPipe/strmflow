use crate::models::SyncExecutionStats;

fn is_rate_limit_or_quota_error(low: &str) -> bool {
    low.contains("ratelimitexceeded")
        || low.contains("userratelimitexceeded")
        || low.contains("dailylimitexceeded")
        || low.contains("downloadquotaexceeded")
        || low.contains("403_rate_limit")
        || low.contains("quota exceeded")
        || low.contains("rate limit")
}

fn is_permanent_http_error(low: &str) -> bool {
    if is_rate_limit_or_quota_error(low) {
        return false;
    }
    low.contains("http 403")
        || low.contains("(403")
        || low.contains("status 403")
        || low.contains("http 404")
        || low.contains("(404")
        || low.contains("status 404")
        || low.contains("http 410")
        || low.contains("(410")
        || low.contains("status 410")
        || low.contains("http 451")
        || low.contains("(451")
        || low.contains("status 451")
        || low.contains("filenotdownloadable")
        || low.contains("cannotdownloadfile")
        || low.contains("cannotdownloadabusivefile")
        || low.contains("insufficientfilepermissions")
        || low.contains("teamdrivefilenotfound")
        || low.contains("appnotauthorizedtofile")
        || low.contains("exportsizelimitexceeded")
        || low.contains("domainpolicy")
}

fn is_permanent_os_error(low: &str) -> bool {
    // ENAMETOOLONG / EINVAL / EROFS / EACCES / EPERM / ENOENT across Linux, macOS, and Windows.
    low.contains("enametoolong")
        || low.contains("file name too long")
        || low.contains("filename or extension is too long")
        || low.contains("(os error 36)")
        || low.contains("(os error 63)")
        || low.contains("(os error 206)")
        || low.contains("einval")
        || low.contains("invalid argument")
        || low.contains("filename, directory name, or volume label syntax is incorrect")
        || low.contains("the parameter is incorrect")
        || low.contains("(os error 22)")
        || low.contains("(os error 87)")
        || low.contains("(os error 123)")
        || low.contains("erofs")
        || low.contains("read-only file system")
        || low.contains("write protected")
        || low.contains("(os error 30)")
        || low.contains("(os error 19)")
        || low.contains("eacces")
        || low.contains("eperm")
        || low.contains("permission denied")
        || low.contains("operation not permitted")
        || low.contains("access is denied")
        || low.contains("(os error 13)")
        || low.contains("(os error 1)")
        || low.contains("(os error 5)")
        || low.contains("enoent")
        || low.contains("no such file or directory")
        || low.contains("cannot find the file specified")
        || low.contains("cannot find the path specified")
        || low.contains("(os error 2)")
        || low.contains("(os error 3)")
}

pub(crate) fn is_non_retryable_apply_error(err: &str) -> bool {
    let trimmed = err.trim();
    if trimmed.starts_with("元数据回传跳过：")
        || trimmed.starts_with("本地新增元数据回传跳过：")
        || trimmed.contains("unsafe relative path")
        || trimmed.contains("escapes root")
        || trimmed.contains("path traversal")
        || trimmed.contains("越界超出根目录")
        || trimmed.contains("经过无法解析的符号链接")
        || trimmed.contains("相对路径包含")
        || trimmed.contains("相对路径不能")
        || trimmed.contains("只读保护")
    {
        return true;
    }
    let low = trimmed.to_ascii_lowercase();
    is_permanent_http_error(&low) || is_permanent_os_error(&low)
}

pub(crate) fn count_retryable_apply_errors(stats: &SyncExecutionStats) -> usize {
    stats
        .errors
        .iter()
        .filter(|e| !is_non_retryable_apply_error(e))
        .count()
}

pub(crate) fn has_retryable_apply_errors(stats: &SyncExecutionStats) -> bool {
    count_retryable_apply_errors(stats) > 0
}
