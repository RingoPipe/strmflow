use anyhow::Result;
use md5::{Digest, Md5};
use std::path::{Path, PathBuf};

#[cfg(test)]
fn md5_call_counts() -> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, usize>> {
    static COUNTS: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<PathBuf, usize>>,
    > = std::sync::OnceLock::new();
    COUNTS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

#[cfg(test)]
pub(crate) fn test_reset_md5_calls_for_path(path: &Path) {
    if let Ok(mut map) = md5_call_counts().lock() {
        map.remove(path);
    }
}

#[cfg(test)]
pub(crate) fn test_md5_calls_for_path(path: &Path) -> usize {
    md5_call_counts()
        .lock()
        .ok()
        .and_then(|map| map.get(path).copied())
        .unwrap_or(0)
}

pub fn compute_file_md5(path: &Path) -> Result<String> {
    #[cfg(test)]
    if let Ok(mut map) = md5_call_counts().lock() {
        *map.entry(path.to_path_buf()).or_insert(0) += 1;
    }
    use std::io::{BufReader, Read};
    let io_path = crate::path_utils::to_windows_io_path(path);
    let file = std::fs::File::open(io_path.as_ref())?;
    let mut reader = BufReader::new(file);
    let mut hasher = Md5::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match reader.read(&mut buf) {
            Ok(n) => n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err.into()),
        };
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Async wrapper around [`compute_file_md5`] that offloads streaming file I/O and MD5 hashing
/// onto Tokio's blocking thread pool.
pub async fn compute_file_md5_async(path: PathBuf) -> Result<String> {
    tokio::task::spawn_blocking(move || compute_file_md5(&path))
        .await
        .map_err(|e| anyhow::anyhow!("文件 MD5 异步计算任务异常: {e}"))?
}
