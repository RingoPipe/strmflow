use anyhow::{anyhow, bail, Result};
use serde_json::Value;

pub(in crate::updater::docker) struct PullNdjsonScanner {
    line_buf: Vec<u8>,
    max_line_bytes: usize,
}

impl PullNdjsonScanner {
    pub(in crate::updater::docker) fn new(max_line_bytes: usize) -> Self {
        Self {
            line_buf: Vec::new(),
            max_line_bytes,
        }
    }

    fn check_line(raw_line: &[u8], image_ref: &str) -> Result<()> {
        let trimmed = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
        if trimmed.is_empty() {
            return Ok(());
        }
        if let Ok(v) = serde_json::from_slice::<Value>(trimmed) {
            if let Some(err) = v.get("error").and_then(Value::as_str) {
                bail!("拉取镜像 {} 失败: {}", image_ref, err);
            }
        }
        Ok(())
    }

    pub(in crate::updater::docker) fn push(&mut self, chunk: &[u8], image_ref: &str) -> Result<()> {
        let mut rest = chunk;
        while let Some(nl) = rest.iter().position(|&b| b == b'\n') {
            let part = &rest[..nl];
            if self.line_buf.is_empty() {
                if part.len() > self.max_line_bytes {
                    bail!(
                        "拉取镜像 {} 失败: Docker Engine 返回的单行进度超过 {} 字节限制",
                        image_ref,
                        self.max_line_bytes
                    );
                }
                Self::check_line(part, image_ref)?;
            } else {
                let next_len = self
                    .line_buf
                    .len()
                    .checked_add(part.len())
                    .ok_or_else(|| anyhow!("拉取镜像 {} 失败: 响应行长度溢出", image_ref))?;
                if next_len > self.max_line_bytes {
                    bail!(
                        "拉取镜像 {} 失败: Docker Engine 返回的单行进度超过 {} 字节限制",
                        image_ref,
                        self.max_line_bytes
                    );
                }
                self.line_buf.extend_from_slice(part);
                Self::check_line(&self.line_buf, image_ref)?;
                self.line_buf.clear();
            }
            rest = &rest[nl + 1..];
        }

        if !rest.is_empty() {
            let next_len = self
                .line_buf
                .len()
                .checked_add(rest.len())
                .ok_or_else(|| anyhow!("拉取镜像 {} 失败: 响应行长度溢出", image_ref))?;
            if next_len > self.max_line_bytes {
                bail!(
                    "拉取镜像 {} 失败: Docker Engine 返回的单行进度超过 {} 字节限制",
                    image_ref,
                    self.max_line_bytes
                );
            }
            self.line_buf.extend_from_slice(rest);
        }
        Ok(())
    }

    pub(in crate::updater::docker) fn finish(&mut self, image_ref: &str) -> Result<()> {
        if !self.line_buf.is_empty() {
            Self::check_line(&self.line_buf, image_ref)?;
            self.line_buf.clear();
        }
        Ok(())
    }
}
